The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**New**

- The settings file is now `config.toml`. The server renames yours the first time it starts.
- Each plugin keeps everything in its own folder, `plugin_data/<plugin>/`: its options in `config.toml`, and what it saves, such as coins, in files you can read. `data.redb` is converted the first time and kept as `data.redb.old`.
- `Config`: plugins can read and write their own `.toml`, `.json`, and `.yml` files. See the guide of plugins.
- `add_effect` has one more value, `true` or `false`, to show the particles of the effect or not.

**Fixed**

- Players keep the walking speed set by a plugin when another plugin stops.
- When a plugin closes its chest menu, it no longer closes the one of another plugin.
- Packets lost just when the sequence numbers start again are asked for again.
- Liquids with nowhere to go cost less work.
- When a backup fails, the server waits longer before each new try, up to about an hour.

**Before you update**

Type `backup now`, stop the server, and replace the program. To go back to an older version, use that backup: older versions do not read the new files.

What plugins save now reaches the disk about a second later, so a power cut can lose the last second. `stop` and `backup now` save everything.

Compiled plugins still work. To compile again one that uses `add_effect`, add `true` at the end.

If you come from v0.0.2 or older, your worlds are also converted from `.redb` files to Minecraft folders. Opening a world of xo in the game is not tested yet.

Check your download with `SHA256SUMS`. License: MIT.
