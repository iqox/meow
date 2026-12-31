The first version of meow, a server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

meow was called xo before, and its numbers start again here.

**What it has**

- Survival and creative, with crafting, furnaces, enchanting, combat, hunger, farming, liquids, and beds.
- Several worlds at once, imported Bedrock worlds, and backups while the server runs.
- Plugins in Rust, one `.wasm` file each. Start one with `meow new`.

The [guide](https://github.com/iqox/meow/blob/main/docs/README.md) explains how to start.

**If you come from xo**

meow does not update the files of xo. Rename the folder `worlds/main` to `worlds/world`, and call the settings file `config.toml`. The server tells you which options it does not know. Worlds in one `.redb` file do not open.

Check your download with `SHA256SUMS`. License: MIT.
