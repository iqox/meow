The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**New**

- The 91 creatures of the game, created with their eggs, `/summon cow`, or a plugin. They take damage, burn, drown, drop their items and experience, and are saved with the world. They do not move on their own yet, and they never appear by themselves. Turn them off with `mobs = false` in `[gameplay]`.
- Experience drops as orbs that players collect.
- The newest blocks of the game, such as stairs and slabs of wool, concrete, calcite, and snow, no longer appear empty.
- `difficulty` in `[gameplay]` sets how hunger hurts: `peaceful`, `easy`, `normal`, or `hard`.
- Players who come back to a place they already visited download much less data.
- Dropped items burn in lava and fire and break on cactus. Crossbows shoot firework rockets.

**For plugins**

- Choose the messages for joining, leaving, and dying, and how the chat looks, with `join_message`, `leave_message`, `death_message`, and `chat_format`.
- Forms with text, sliders, switches, and lists. Items with descriptions, or locked in their place. Fog for each player, and the device each one plays on.
- `player.title` accepts a subtitle: `player.title(Title::new("Go!").subtitle("Good luck"))`.
- `meow new` adds suggestions of every event for VS Code, Sublime Text, and RustRover, and mistakes in the name of an event suggest the right one.

**Closer to the game**

Water around doors and trapdoors, TNT craters, furnaces that cool down, sand, burning planks, leaves, fireworks recipes, and thirteen enchantments now follow the official server.

**Before you update**

Type `backup now`, stop the server, and replace the program. Creatures are on even if your `config.toml` does not name them, and those already saved in an imported world become visible.

Compiled plugins still work without changes. Plugins that use the new functions need this version of the server.

If you come from v0.1.1 or older, read the [notes of v0.2.0](https://github.com/iqox/meow/releases/tag/v0.2.0) first: the settings file and the saved data of plugins changed.

Check your download with `SHA256SUMS`. License: MIT.
