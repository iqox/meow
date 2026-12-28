The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**New**

- Flint and steel and fire charges light fire, campfires, candles, and TNT. TNT flashes, falls, and explodes, and one TNT lights the next. Fire does not spread. Turn it off with `fire = false` in `[gameplay]`.
- Fights are quieter: players hear only the sound of the damage, without the sounds of swings, strong hits, and critical hits. The server does it with a resource pack of 4 KB. Turn it off with `quiet_hits = false` in `[packs]`.
- A plugin made for a newer version of xo now says so when the server refuses it.

**Before you update**

Type `backup now`, stop the server, and replace the program.

The two options are on even if your `config.toml` does not name them. The game asks each player to download the pack the first time that they join. Whoever refuses it can still play, unless `required` is on, and hears the usual sounds.

Compiled plugins still work without changes.

If you come from v0.1.1 or older, read the [notes of v0.2.0](https://github.com/iqox/xo/releases/tag/v0.2.0) first: the settings file and the saved data of plugins changed.

Check your download with `SHA256SUMS`. License: MIT.
