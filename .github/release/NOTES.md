The first version of meow, a server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

meow was called xo before, and its numbers start again here.

**What it has**

- Survival and creative, with crafting, furnaces, enchanting, combat, hunger, farming, liquids, and beds.
- Several worlds at once, imported Bedrock worlds, and backups while the server runs.
- Plugins in Rust, one `.wasm` file each. Start one with `meow new`.

The [guide](https://github.com/iqox/meow/blob/main/docs/README.md) explains how to start.

**If you come from xo**

Type `backup now`, stop the server, and replace the program with `meow`. Your worlds, settings, backups, and compiled plugins keep working. The folder `config` is not used any more, so you can delete it. The default world is now called `world`: the server renames the folder `worlds/main` by itself, and if you already had another world called `world`, rename that one before. A plugin that wrote to `main` has to write to `world`, and `is_main_world` is now `is_default_world`. The generator `terrain` is gone, and the [guide](https://github.com/iqox/meow/blob/main/docs/worlds.md#the-land-of-a-world) says how to open a world that used it. Creatures are gone too: `mobs` and `mob_ai` in `config.toml` do nothing, so you can delete those lines too, and a plugin that used `spawn_mob` has to stop using it. To build a plugin again, change `xo` and `xo-plugin` to `meow` and `meow-plugin` in its `Cargo.toml`, and write `use meow::*;`.

Check your download with `SHA256SUMS`. License: MIT.
