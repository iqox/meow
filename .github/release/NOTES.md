The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**New**

- The server creates the folder `plugins` when it starts, and says what to put there while it is empty.
- The settings are now in `configuration.toml`, and a new main world is `worlds/main.redb`, next to the others. The server renames your `xo.toml`, and a world that your settings call `world.redb` stays where it is.
- Mending repairs a worn item before you get the experience.

**Fixed**

- Elytra wear out while you glide, and stop working before they break.
- Armour with Curse of Binding stays on until it breaks or you die.
- Leaving the game no longer puts out fire or gives your air back.
- A player who carried more than 255 items in one stack can join again.

To update, replace the program and keep your files. Plugins made for v0.0.1 still work.

Check your download with `SHA256SUMS`. License: MIT.
