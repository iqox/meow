The first version of meow, a server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

meow was called xo before, and its numbers start again here.

**What it has**

- Survival and creative, with crafting, furnaces, enchanting, combat, hunger, farming, liquids, and beds.
- Several worlds at once, imported Bedrock worlds, and backups while the server runs.
- The 91 creatures of the game, created with their eggs, `/summon cow`, or a plugin. They never appear by themselves. They only move on their own with `mob_ai = true`, which is experimental.
- Plugins in Rust, one `.wasm` file each. Start one with `meow new`.

The [guide](https://github.com/iqox/meow/blob/main/docs/README.md) explains how to start.

**If you come from xo**

Type `backup now`, stop the server, and replace the program with `meow`. Your worlds, settings, backups, and compiled plugins keep working. The folder `config` is not used any more, so you can delete it. To build a plugin again, change `xo` and `xo-plugin` to `meow` and `meow-plugin` in its `Cargo.toml`, and write `use meow::*;`.

Check your download with `SHA256SUMS`. License: MIT.
