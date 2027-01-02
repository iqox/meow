# Plugins

A plugin is one `.wasm` file in the `plugins/` folder. meow loads the plugins
when it starts, and each world runs its own copy of each plugin.

Start with [your first plugin](#your-first-plugin), then build a game from the
[tutorials](#make-a-small-game). For larger examples, see
[`examples/spleef`](../examples/spleef) for an arena with rounds,
[`examples/duel`](../examples/duel) for a duel that saves wins, or
[`examples/demo`](../examples/demo) for more of the plugin API.

## Your first plugin

You need a Rust toolchain with Cargo. Add the WebAssembly target once:

```
rustup target add wasm32-wasip1
```

In the folder of the server:

```
meow new greeter
```

This creates `greeter/Cargo.toml` (the build settings and the meow library)
and `greeter/src/lib.rs` (your code). Replace the contents of `src/lib.rs`
with the example below and build from the server folder:

```
meow build greeter
```

`meow build` puts the finished file in `plugins/greeter.wasm` for you.
When the server is already running, type `reload` in its console. Otherwise,
it reads the file when it starts. Join and try `/heal` or `/heal 5`.

If you are working from the meow source checkout, run
`cargo run -- new greeter` and `cargo run -- build greeter` there instead.
After building, the folders look like this:

```text
server/
  greeter/
    Cargo.toml
    src/
      lib.rs
  plugins/
    greeter.wasm
```

```rust
use meow::*;

#[event]
fn join(player: Player) {
    player.message("Welcome!");
}

#[event]
fn break_block(block: Block) -> Answer {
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

### Editor suggestions

Open the plugin folder in VS Code and accept the recommended rust-analyzer
extension. In a Rust file with `use meow::*;`, type `event` at the top level and
press Ctrl+Space to see the event list. Type `event join` to narrow it down.
Each suggestion describes when the event runs and inserts a full function.
If you already wrote `#[event]`, type the event name alone on the next line,
without `fn`, and choose the suggestion that has no attribute. Type `command`
for a full command or `command_fn` after an existing command attribute.

- In Sublime Text, choose **Browse Packages** from the **Preferences** menu and copy
  `editors/meow.sublime-completions` into the `User` folder there. In a Rust
  file, type `event`, an event name, or `command`, and press Ctrl+Space.
- In RustRover, close the editor and copy `editors/meow.xml` into `templates`
  in its [configuration directory](https://www.jetbrains.com/help/rust/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html#config-directory).
  Create `templates` if needed. With Settings Sync for live templates, use
  `settingsSync/templates`. Reopen the editor, choose **Insert Live Template**
  from the **Code** menu and look for the meow group. You can also type `event_join` or
  `command` and press Tab. After an existing `#[event]`, type `join` and
  press Tab to insert just the function.

If you mistype an event name, the compiler suggests the closest event.
If a parameter name is wrong, it lists the names accepted by that event.
Outside the meow source checkout, `meow new` pins the SDK to the release of the meow that ran it.
The `join_message`, `leave_message`, `chat_format` and `death_message`
templates require an SDK newer than that release.

### The Rust used here

- `use meow::*;` brings in meow's plugin tools. `fn` starts a function.
  `#[event]` tells meow to call it when something happens, and `#[command]`
  makes it available as a command in the game.
- `let` names a value, and `let mut` lets you change it later. A `struct`
  groups named values. A `static` gives a long-lived name to a value such as
  a [save key](#saved-data).
- `Option<u8>` is either a whole number from 0 to 255 in `Some(number)`, or
  `None`. Here, `unwrap_or(20)` uses 20 if the player left the number out.
  `if let Some(value) = ...` runs its block only when a value is present.
- `-> Answer` says what the function gives back. The last expression without
  a semicolon is the result, so `allow()` is the answer at the end of
  `break_block`. `return deny(...)` sends the answer early.
- Text in quotes can be borrowed as `&str`. Use `String` for owned text, such
  as the result of `format!("Hello {name}!")`. An `&` lets a function read an
  existing value, as in `&title` or `&[HudElement::Health]`. An `&mut`
  also lets it make changes. `&'static str` works for fixed text in quotes.
- A closure is a small function written inline. The bars in `|player: Player|`
  hold its inputs. Empty bars `||` mean it takes no input, and `|_|` ignores
  an input. `move` lets delayed code carry values such as `player` with it.

### Units, slots and coordinates

| In the guide | How to read it |
|---|---|
| Ticks | At full speed, 20 ticks are one second. `seconds(3)` gives 60 ticks. |
| `Title::times(5, 40, 10)` | Fade in for 5 ticks, stay for 40, then fade out for 10. |
| Slots | The hotbar is 0–8. A chest menu uses 0–26 for three rows or 0–53 for six, from left to right and top to bottom. |
| `[x, y, z]` | X runs east–west, Y is height, and Z runs north–south. A `Position` has `x`, `y` and `z` fields and can hold fractional coordinates. |

## Reload

`reload` reads the `plugins/` folder again. It opens the new files, closes the
ones that are gone and restarts the ones that changed; the others keep what they
remember. A restarted plugin receives `start`, not a `join` for each player who
was already inside: use `players()` there. If a file is wrong, nothing changes
and the answer says why.

`prepare` registers custom items, blocks and rules for loading the plugin.
`start` runs for each world instance when the plugin begins running in it.
Use it for work in that world, such as drawing a map. Restart the server after
changing [packs or registrations](#items-blocks-and-packs).

## Events

The function name chooses the event. meow matches event parameters by name, so
use the names and types in the table and leave out the ones you do not need.
For example, `fn death(killer: Option<Player>)` asks only for the killer.
`if let Some(killer) = killer` handles deaths that have a killer.
A [state parameter](#remembering-things) can have a name you choose.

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
| `join_message` | `player: Player` | text |
| `leave_message` | `name: String` | text |
| `chat_format` | `player: Player`, `message: String` | text |
| `death_message` | `player: Player`, `killer: Option<Player>`, `cause: String` | text |
| `sprint` | `player: Player`, `is_sprinting: bool` | no |
| `swim` | `player: Player`, `is_swimming: bool` | no |
| `glide` | `player: Player`, `is_gliding: bool` | no |
| `fly` | `player: Player`, `is_flying: bool` | no |
| `change_mode` | `player: Player`, `mode: GameMode` | no |
| `open_container` | `player: Player`, `block: Block` | no |
| `close_container` | `player: Player`, `block: Block` | no |
| `run_command` | `player: Player`, `line: String` | yes |
| `throw_projectile` | `player: Player`, `projectile: String` | yes |
| `explosion` | `position: Position`, `power: f32` | yes |
| `teleport` | `player: Player`, `position: Position` | yes |
| `sleep` | `player: Player`, `block: Block` | no |
| `wake` | `player: Player` | no |
| `effect_added` | `player: Player`, `effect: String`, `level: u8`, `ticks: u32` | no |
| `effect_ended` | `player: Player`, `effect: String` | no |
| `healed` | `player: Player`, `amount: f32` | no |
| `level_changed` | `player: Player`, `before: u16`, `level: u16` | no |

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
`open_container` and `close_container` name the chest, furnace or other block
(to refuse opening one, answer `click_block`),
`scene_ended` runs when a player's camera returns at the end of a scene, and
`touched` runs when a player clicks or hits a display shown by that plugin.

### Before an action

Events marked **yes** ask before the action. Return `allow()` or
`deny("the reason")` as an `Answer` to decide what happens.
`allow_if(is_right)` allows or refuses without a text. In `pick_up_item`, a
refusal shows no message in chat. In `break_block`, `allow().without_drops()` breaks the block without dropping
items. In `hurt`, `allow().with_damage(0.5)` sets the damage and `allow().without_critical()` removes the critical hit (both can be used together). In `dying`, `allow().keep_items()` keeps the player's items and `allow().respawn_at([x, y, z])` brings the player back at once at that place. In other events these act like `allow()`. Without an answer it is allowed.
`run_command` gets what the player wrote without the `/`, such as `spawn` or
`give Ana diamond`, and capital letters as they were written. `throw_projectile`
covers snowballs, eggs, pearls, potions, arrows, tridents and fishing hooks.
Refusing an `explosion` leaves the blocks whole, and players near it are still
hurt. Buckets ask with `place_block` when they are emptied and with
`break_block` when they are filled. `teleport` asks when a pearl or a chorus
fruit is about to move a player; `/tp` asks with `run_command`, and a plugin's
own `player.teleport` does not ask that plugin.

In `chat`, `drop_item`, `hurt`, `dying`, `pick_up_item`, `move_items`, `run_command`, `throw_projectile` and `teleport`,
`block_at` gives `None` and `is_loaded` gives `false`. Orders given inside these events, such as `player.message`, happen on the next
tick. In events that can answer, `player.take_item` takes nothing and returns
`false`, `player.count_item` gives 0, `player.is_cooling_down` gives `false`,
and `open_copy`, `Recording::start`, `recording.stop`, `replay.play`,
`playback.tick`, `Bot::spawn`, `Display::show`, `player.aims_at` and
`Building::copy` give `None`, while `is_copy()` still answers normally.

### Changing the game's messages

Return a `String` to show your own message, or an empty string to hide it.
With `Option<String>`, return `Some(text)` to choose the message and
`None` to let the next plugin answer. The first text wins, even if it is
empty. If no plugin supplies text, or a formatter fails or runs out of time,
meow sends the usual message in each player's game language.

`join_message` runs when the player connects, and `player.name()` already
works there. Moving between worlds skips the arrival and departure messages.
`chat_format` runs after `chat` allows the message. The player's words
arrive with colour codes removed and line breaks turned into spaces. Your
own format can use colours and is limited to 512 characters on one line.
`death_message` changes the announcement and the text on the death screen.

```rust
use meow::*;

#[event]
fn join_message(player: Player) -> String {
    format!("§a+ {}", player.name())
}

#[event]
fn leave_message(name: String) -> String {
    format!("§c- {name}")
}

#[event]
fn chat_format(player: Player, message: String) -> String {
    format!("[Racer] {}: {message}", player.name())
}

#[event]
fn death_message(player: Player, killer: Option<Player>, cause: String) -> Option<String> {
    let killer = killer?;
    Some(format!("{} beat {} ({cause})", killer.name(), player.name()))
}
```

### After an action

Use `broke_block` for a reward that depends on a successful break or
`was_hurt` to react to damage that already landed. These events are also
places to check or take items. To stop the action itself, use `break_block`
or `hurt` instead.

`click_block` runs once for each click on any block. `deny` stops everything that
the click would do: open the block, use it, or place what is in the hand.

`drop_item` gives the short name of the item, such as `"diamond"`. `moved` only
runs when the player enters a different block.

`block.positions()` returns every position that changes, starting with
`block.position()`, or only its own position in `click_block`, `block_at`, and
`projectile_hit`. If a break or placement would change more than 64 positions,
it is refused when a plugin hears that event.

## Commands

The parameters of the function are the arguments of the command. meow checks them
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
use meow::*;

#[derive(Choice)]
enum Shop {
    Open,
    Close,
}

#[command("Opens or closes the shop", operator)]
fn shop(action: Shop) -> &'static str {
    match action {
        Shop::Open => "The shop is open",
        Shop::Close => "The shop is closed",
    }
}
```

When the first parameter is a `Player`, it is who typed the command.
`operator` in the attribute limits the command to operators. `match` chooses
the line that fits the input.

A command can return a text reply or use `Some(text)` to reply and `None` to
stay quiet. With `Result`, use `Ok(text)` for success or `Err(text)` for a
failure. These commands show both forms:

```rust
use meow::*;

#[command("Shows a hint when asked")]
fn hint(show: bool) -> Option<&'static str> {
    if show {
        Some("Look for gold")
    } else {
        None
    }
}

#[command("Tries a door code")]
fn door(code: u8) -> Result<&'static str, &'static str> {
    if code == 7 {
        Ok("The door opens")
    } else {
        Err("Try again")
    }
}
```

## Showing things and playing sounds

- `player.title("Go!")` shows a title on screen. For a subtitle or custom times,
  use `player.title(Title::new("Go!").subtitle("Last one wins").times(0, 20, 5))`.
  The times are in ticks. `player.clear_title()` clears it.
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
  remembers. [Lantern Countdown](#lantern-countdown) shows a complete menu.

  `button_with_image("Play", "textures/items/diamond_shovel", enter)` adds a
  picture. In a closure write the type: `|player: Player| player.message("Hi")`.
  A new menu replaces the one that is open.
- `player.show_chest(menu)` shows a chest menu with `rows(3)` or `rows(6)` where
  items cannot be taken out, and `player.close_chest()` closes it.
  [Relic Vault](#relic-vault) uses a chest slot as a button.

## Game mode, state and items

- `player.account_id()` returns a key you can use for a scoreboard or match
  history. It starts with `xuid:` for an Xbox account and `uuid:` for a login
  without an Xbox ID. It returns `None` for bots. Treat an offline ID as
  client-supplied. For ordinary per-player saves, [saved data](#saved-data)
  already picks the account for you.
- `player.locale()` returns the language code sent by the client, such as
  `es_MX`. Pick a default language when it returns `None` or your plugin
  has no matching translation.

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
  `player.has_effect(Effect::Regeneration)` checks whether it is still running,
  `player.clear_effects()` removes all effects, `player.set_food(19)` sets
  food up to 20, and `player.pause_hunger(true)` pauses hunger for that player.
- `player.hurt(4.0)` deals normal damage, `player.kill()` kills the player,
  `player.set_max_health(40.0)` changes maximum health,
  `player.set_absorption(4.0)` gives two yellow hearts (one point is half a
  heart). Damage uses these points first. Pass `0.0` to clear the shield.
  Amounts from 0 to 1,020 are accepted.
  `player.set_experience(5, 0.5)` sets the experience level and bar, and
  `player.ignite(seconds(5))`, `player.set_burning(true)`, and
  `player.extinguish()` control fire.
- `player.push([x, y, z])` pushes the player, `player.lift([x, y, z])` pushes
  without fall damage from that height, `player.freeze()` / `player.unfreeze()`
  hold or release the player, `player.allow_flight(true)` allows flying, and
  `player.set_walk_speed(0.2)` / `player.set_fly_speed(0.1)` change movement
  speeds.
- `player.is_sneaking()` reads whether the player is crouching, and
  `player.reset_fall_distance()` clears the fall so far. Any distance they
  fall after the reset still counts. To launch them, use `lift`.
- `player.is_flying()` reads active flight. Call `player.allow_flight(true)`
  before using `player.set_flying(true)` in survival. `set_flying(false)`
  ends active flight. Spectators keep flying.
- `player.set_respawn(position)` sets the respawn point,
  `player.protect(ticks)` protects the player from damage for that many ticks,
  `player.send_to_world("lobby")` moves the player to another open world,
  `player.transfer("example.com", 19132)` sends the player to another server,
  and `player.kick("reason")` disconnects them.
- `player.set_name_tag("text")` / `player.clear_name_tag()`,
  `player.set_text_below_name("10 wins")` sets text under the name tag,
  `player.set_list_name("text")` / `player.clear_list_name()`, and
  `player.hide_from(other)` / `player.show_to(other)` change how the player is
  seen. `player.set_always_show_name_tag(false)` makes the tag show when
  someone looks at the player. Pass `true` to restore the usual always-shown
  setting. Use `set_name_tag("")` to blank the name text and
  `clear_name_tag()` to restore the player's name.
- `player.set_skin(&pixels, false)` changes a connected player's uniform. It stays while the player is connected, even if they pick another skin in the game.
  Supply exactly 16,384 bytes of raw 64 by 64 RGBA pixels. Pass `true` for
  slim arms. The skin lasts until it is replaced or the player disconnects.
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
  or restarts), and `is_loaded(position)` tells whether a position is loaded.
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
  Use `drop_item_with_motion(position, "gold_ingot", [0.0, 0.2, 0.0], 20)`
  to toss a prize upward and let players pick it up after one second. The
  delay is in ticks (0 to 32,766) and nearby matching stacks may merge.
- `Firework::new().flying_for(30).burst(Burst::new(BurstShape::Star, &[Dye::Red]).with_trail()).launch(position)`
  launches a celebratory firework (up to 16 per tick, 7 bursts per rocket, and 8
  colours per burst).
- `set_combat(Combat::new().fall_damage(false).instant_respawn(true).keep_items(true))`
  sets combat rules, `show_health_below_names("text")` shows health below names,
  and `show_scores_in_list("Duels won")` shows scores in the player list.
  `set_combat(None)`, `hide_health_below_names()`, and `hide_scores_in_list()`
  undo them, and so does removing the plugin.
- `is_default_world()` returns `true` in the default world and `false` in other worlds.
- `Position` can be built from both `[f32; 3]` and `[i32; 3]`, so
  `player.teleport([4, 64, 4])` works directly, and
  `player.teleport_facing(position, 0.0, 90.0)` also sets where they look.
- `player.name()` gives the player's name, `player.position()` returns
  `Option<Position>`, and `players()` lists the players in this world.
  `block_at([4, 64, 4])` gives `Option<Block>` for a loaded position.
  Use `block.position()` for that block's integer coordinates.
- Unknown item, block, enchantment, effect, projectile or sound names do nothing
  and are written once in the server log with the name of the plugin.

## Displays

`Display::text("Hello")`, `Display::item("diamond")`,
`Display::block("stone")` and `Display::character(player)` (using the skin of a
player in the world) show floating text, items, blocks and NPCs in the world,
with `.at(position)`, `.scale(2.0)`, `.labelled("Shop")`, `.watching(8.0)` and
`.only_for(player)`:

```rust
use meow::*;

#[command("Shows a sample display", operator)]
fn sample_display(player: Player) {
    let Some(position) = player.position() else {
        return;
    };
    if let Some(shop) = Display::character(player)
        .labelled("Shop")
        .watching(8.0)
        .at(position)
        .show()
    {
        shop.set_text("Open!");
    }
}

#[event]
fn touched(player: Player, is_hit: bool) {
    player.message(if is_hit { "Ouch!" } else { "Welcome to the shop" });
}
```

- `show()` returns `Option<Shown>` (or `None` over the limit of 256 per plugin,
  when the skin player is missing, with invalid values, or in events that can
  answer).
- `touched` only fires for the plugin that showed that display. When
  `is_hit` is true the player hit it. Otherwise they interacted with it.
- Save the returned `Shown` to compare it with the `display` in `touched` or
  to call `shop.move_to(position)` and `shop.remove()` later.
- A plugin can only change and remove displays that it made, and they leave when
  the plugin stops, restarts, or is removed on reload.

## Bots

A plugin can spawn bots (players that the plugin moves). `Bot::new("Bot").spawn()`
returns `Option<Player>` (or `None` over the world limit or in events that can
answer):

```rust
use meow::*;

#[command("Places a practice bot", operator)]
fn practice_bot(player: Player) {
    let Some(position) = player.position() else {
        return;
    };
    if Bot::new("Practice")
        .at(position)
        .facing(90.0)
        .spawn()
        .is_none()
    {
        player.message("Could not place the bot.");
    }
}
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

`after` runs a function once after the given number of ticks. `every` repeats
it. Both return a `Timer` with `cancel()`. A player's logout does not cancel a
timer. Use `leave` to clear entries for players who leave. A timer stays with
its plugin instance and disappears if that instance is stopped or restarted.

## Remembering things

Think of plugin state as a notebook for the current world. Define its fields
in a struct. `#[derive(Default)]` lets meow start with empty lists, zeroes or
`None` for the fields shown in this guide. Ask for `&mut Match` to read or
change that notebook in an event, command, menu button or timer:

```rust
use meow::*;

#[derive(Default)]
struct Match {
    round: u32,
}

#[command("Starts a round after three seconds", operator)]
fn next_round() {
    after(seconds(3), open_round);
}

fn open_round(game: &mut Match) {
    game.round += 1;
    broadcast(format!("Round {} is open", game.round));
}
```

A function can ask for one struct. Each world has its own, and it is lost when
the server stops or the plugin changes. Use [`Saved`](#saved-data) for values
such as points that should still be there after a restart.

## Options

To let the owner of the server change values in a file, list them with
`options!`:

```rust
use meow::*;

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
For `plugins/greeter.wasm`, the owner edits `plugin_data/greeter/config.toml`
and types `reload` in the server console.

An option missing from the file keeps its default. An unknown name, a wrong
type, or a number out of range stops the server from starting, or is refused on
`reload` without changing anything. A `reload` that changes a value restarts
only that plugin.

## Saved data

`saved` and `ranked` keep values on disk across restarts and across worlds. Each
plugin only reaches its own keys, named with 1 to 64 characters of `a-z`, `0-9`,
and `_`.

```rust
use meow::*;

static COINS: Saved<i64> = ranked("coins");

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
  `top(count).then(...)` (up to 100 entries, with `name: String` and
  `value: i64` on each `Place`).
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
use meow::*;

static KITS: Config = config("kits.json");
static ARENA: Config = config_from("arena.yml", "red:\n  size: 2\n");

#[command("Sets the size of a team", operator)]
fn size(player: Player, team: String, new_size: u8) {
    let old: u8 = ARENA.get(&format!("{team}.size")).unwrap_or(1);
    ARENA.set(&format!("{team}.size"), new_size);
    KITS.set("last.place", player.position());
    player.message(format!("{old} -> {new_size}"));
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

`resource_pack!("../ruby.mcpack")` looks one folder above `src/lib.rs`.
To try this example, put [`ruby.mcpack`](../examples/ruby/ruby.mcpack) beside
your plugin's `Cargo.toml`.

```rust
use meow::*;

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
use meow::*;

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
        tell_world("world", format!("{} won!", player.name()));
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
use meow::*;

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

`Building::copy(from, to)` saves a blueprint of loaded blocks in a box
(`Option<Building>`, at most 8 per plugin). The box can contain up to
262,144 blocks and must fit within the world's height.
`.turned(quarters)` and `.mirrored()` (east-west) choose how it is placed
without making extra copies on the server, `.paste(position)` pastes it
(copying and pasting count toward the 262,144 filled blocks per tick, and a
large one appears over several ticks), and `.forget()` drops it.

```rust
use meow::*;

#[command("Copies and turns a gate", operator)]
fn copy_gate(player: Player) {
    if let Some(gate) = Building::copy([0, 64, 0], [4, 68, 4]) {
        gate.turned(1).mirrored().paste([20, 64, 20]);
        gate.forget();
    } else {
        player.message("Load the template area first.");
    }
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
use meow::*;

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
use meow::*;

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

## Make a small game

Each game below is a separate plugin. For each one, run `meow new` with the
given name, paste the whole example into that project's `src/lib.rs`,
then run `meow build` with the same name and type `reload` in the server
console. The games use stock items and need no extra files.

### Lantern Countdown

Race to light a lantern. The first person to type `/spark` after the signal
wins. Create and build the plugin as `lantern-countdown`.

1. `/lantern` opens a menu. Its Start button calls `begin`.
2. `begin` puts the game into its counting phase and sets a three-second
   timer. The timer calls `light`, which opens the race.
3. `/spark` checks the phase. The first valid claim sets it back to idle, so a
   second player cannot win the same round.

```rust
use meow::*;

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Counting,
    Ready,
}

#[command("Opens Lantern Countdown")]
fn lantern(player: Player) {
    let menu = Menu::new("Lantern Countdown")
        .text("Type /spark as soon as the lantern lights.")
        .button("Start", begin)
        .button("Close", |_| {});
    player.show_menu(menu);
}

fn begin(player: Player, phase: &mut Phase) {
    if !matches!(phase, Phase::Idle) {
        player.message("A round is already open.");
        return;
    }
    *phase = Phase::Counting;
    broadcast("The lantern lights in three seconds...");
    after(seconds(3), light);
}

fn light(phase: &mut Phase) {
    *phase = Phase::Ready;
    broadcast("The lantern is lit! Type /spark.");
}

#[command("Tries to claim the lantern")]
fn spark(player: Player, phase: &mut Phase) -> Result<(), &'static str> {
    match phase {
        Phase::Idle => return Err("Start a round with /lantern."),
        Phase::Counting => return Err("Too soon!"),
        Phase::Ready => {}
    }
    *phase = Phase::Idle;
    broadcast(format!("{} claimed the lantern!", player.name()));
    Ok(())
}
```

In the same world, have one player open `/lantern` and choose Start. Try
`/spark` before the signal, then have two players try it after the signal.
Only one should win. You can also try all three phases on your own.

### Relic Vault

Pick the gem that matches the clue in a chest menu. Create and build
`relic-vault`.

1. `/vault` puts a clue in the menu title and two items in clickable slots.
2. Each slot calls a different function. The correct one records the player's
   name in a set, then gives the prize and closes the chest.
3. A set holds each name once. `insert` returns `false` if the name was
   already there, so reconnecting in the same world cannot reset a claim.
   This notebook lasts until the plugin instance restarts.

```rust
use std::collections::BTreeSet;
use meow::*;

#[derive(Default)]
struct Vault {
    claimed: BTreeSet<String>,
}

#[command("Opens the Relic Vault")]
fn vault(player: Player) {
    let menu = ChestMenu::new("Pick the green gem")
        .rows(3)
        .slot(11, Item::new("redstone").named("Red relic"), wrong)
        .slot(15, Item::new("emerald").named("Green relic"), claim);
    player.show_chest(menu);
}

fn wrong(player: Player) {
    player.message("Try the other gem.");
}

fn claim(player: Player, vault: &mut Vault) {
    player.close_chest();
    if vault.claimed.insert(player.name()) {
        player.give("emerald");
        player.show_toast("Vault opened", "You found the relic!");
    } else {
        player.message("You already found this relic.");
    }
}
```

Use `/vault` and tap the red relic first. Then tap the green one with room in
your inventory. Reopen the vault and tap green again to check that it gives
only one prize.

### Trophy Keeper

Earn three stamps from a display and unlock a painted map. Create and build
`trophy-keeper`.

1. `start` draws the map for this world. An operator uses `/place-keeper` in
   an open area to place the display. The plugin remembers which display it
   placed so it can replace it and recognize it in `touched`.
2. Hit the keeper to collect a stamp. `Saved<i64>` keeps the count for each
   player on disk. The code in `then` runs after meow changes the count.
3. Interact with the keeper to check the count. At three stamps the map is
   unlocked, and you can collect it again if you lose it.

```rust
use meow::*;

options! {
    "Name shown above the keeper"
    keeper_name: String = "Trophy Keeper",
}

static STAMPS: Saved<i64> = saved("stamps");

#[derive(Default)]
struct Booth {
    keeper: Option<Shown>,
}

#[event]
fn start() {
    let picture = Picture::new(128, 128)
        .fill([20, 40, 120])
        .rectangle(28, 24, 72, 48, [255, 210, 0])
        .rectangle(58, 72, 12, 20, [255, 210, 0])
        .rectangle(44, 92, 40, 8, [255, 210, 0]);
    draw_map("trophy", picture);
}

#[command("Places the trophy keeper where you stand", operator)]
fn place_keeper(player: Player, booth: &mut Booth) -> Result<(), &'static str> {
    let Some(position) = player.position() else {
        return Err("Could not read your position.");
    };
    let Some(keeper) = Display::character(player)
        .labelled(&options().keeper_name)
        .at(position)
        .show()
    else {
        return Err("Could not place the keeper.");
    };
    if let Some(old) = booth.keeper.replace(keeper) {
        old.remove();
    }
    player.message("Step back. Hit for a stamp, interact for the map.");
    Ok(())
}

#[event]
fn touched(player: Player, display: Shown, is_hit: bool, booth: &mut Booth) {
    if booth.keeper != Some(display) {
        return;
    }
    if is_hit {
        STAMPS.add(player, 1).then(move |total| {
            player.message(format!("Stamps: {total}"));
        });
    } else {
        STAMPS.get(player).then(move |total| {
            if total >= 3 {
                player.give(Item::map("trophy"));
            } else {
                player.message(format!("You have {total} of 3 stamps."));
            }
        });
    }
}
```

Place the keeper and interact before earning any stamps. Hit it three times,
then interact again with room for the map. To try persistence, stop the server
normally, start it again and place the keeper again. Your stamps should still
unlock the map. You can rename the keeper in
`plugin_data/trophy-keeper/config.toml`, reload and place it with the new name.

## Limits

A plugin cannot open files or the network. In each tick it may use 50 million
units of work, about 25 ms, and speak 10,000 times to the server and fill 262,144 blocks; it may use 64 MiB of
memory. When it goes over a limit or panics, meow writes why in the log and starts
it again, without what it remembered. After three failures it stays off until
the server restarts, and the world goes on without it.

`println!` writes to the server log. If a command does nothing, check the
console or the `logs/` folder for your plugin's name. Files are written there
when [log retention](settings.md#logs) is enabled. For a build error, start
with the first error from `meow build` and the line it names in `src/lib.rs`.

## Ask a player for match settings

`show_form` calls your function once after a valid submission. Answers arrive in the order you added the fields. Closing the form or sending an invalid answer does not call your function.

```rust
use meow::*;

#[command("Set up a lantern race")]
fn lantern_race(player: Player) {
    let form = Form::new("Lantern race")
        .text("Team name", "Fireflies", "")
        .slider("Laps", 1, 5, 2, 3)
        .toggle("Night race", true)
        .dropdown("Trail", &["Forest", "River"]);
    player.show_form(form, |player, answers| {
        if let [FormValue::Text(team), FormValue::Slider(laps), FormValue::Toggle(night), FormValue::Dropdown(trail)] = answers.as_slice() {
            player.message(format!("{team}: {laps} laps, night: {night}, trail: {trail}"));
        }
    });
}
```

## Close forms when a round starts

Call `close_forms` to dismiss forms and discard any queued forms for a player.

```rust
use meow::*;

#[command("Start the round")]
fn start_round(player: Player) {
    player.close_forms();
    player.message("The round starts now!");
}
```

## Add item descriptions

```rust
use meow::*;

#[command("Pick up a trail guide")]
fn trail_guide(player: Player) {
    player.give(Item::new("book").named("Forest trail").lore(["Follow the markers.", "Finish at the bridge."]));
}
```

## Keep kit items in the inventory

`ItemLock::Slot` prevents moves and drops. `ItemLock::Inventory` allows the player to rearrange the item in their own inventory.

```rust
use meow::*;

#[command("Hand out race supplies")]
fn race_kit(player: Player) {
    player.set_item(0, Item::new("compass").locked(ItemLock::Slot));
    player.set_item(1, Item::new("clock").locked(ItemLock::Inventory));
}
```

## Give tools for an adventure course

Use block names to describe what a player can break or place on in Adventure mode.

```rust
use meow::*;

#[command("Get the bridge course kit")]
fn bridge_kit(player: Player) {
    player.set_game_mode(GameMode::Adventure);
    player.set_item(0, Item::new("diamond_shovel").can_destroy(&["dirt"]));
    player.set_item(1, Item::new("oak_planks").count(2).can_place_on(&["stone"]));
}
```

## Switch natural healing off or back on

This setting changes healing from hunger and Peaceful mode for one player. Hunger and potion healing still work.

```rust
use meow::*;

#[command("Set natural healing in the endurance race")]
fn race_healing(player: Player, enabled: bool) {
    player.set_natural_regeneration(enabled);
}
```

## Pick a control hint

`device_platform` reports `mobile`, `desktop` or `console`. `input_mode` reports the last known control mode. Both are optional hints supplied by the client.

```rust
use meow::*;

#[command("Get a steering hint")]
fn steer_hint(player: Player) -> String {
    match player.input_mode().as_deref() {
        Some("touch") => "Tap the marker".to_owned(),
        Some("controller") => "Aim at the marker with the right stick".to_owned(),
        _ => "Look at the marker".to_owned(),
    }
}
```

## Change the fog for one player

Pass fog names from Minecraft or an active resource pack. Pass an empty list to return the player to the normal fog.

```rust
use meow::*;

#[command("Enter or leave the mist")]
fn mist(player: Player, enter: bool) {
    if enter {
        player.set_fog(&["minecraft:fog_ocean"]);
    } else {
        player.set_fog(&[]);
    }
}
```

## Use effects in a floating maze

Health Boost increases the player's maximum health while the effect lasts. Levitation and Darkness are sent to the client. Effects tied to raids, trades, or mob spawning have an icon and duration in meow.

```rust
use meow::*;

#[command("Enter the floating maze")]
fn floating_maze(player: Player) {
    player.add_effect(Effect::HealthBoost, 2, 120, true);
    player.add_effect(Effect::Levitation, 1, 40, true);
    player.add_effect(Effect::Darkness, 1, 120, false);
}
```
