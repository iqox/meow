This version makes meow smaller and faster. It is for Minecraft: Bedrock Edition 1.26.70 (protocol 2259) and runs without Rust.

**What changed**

- The Windows program went from 33 MB to 24 MB.
- With 200 test players walking in one place, a normal turn of the server takes about half the time. The data sent to each player is the same.
- Packets that are the same for many players are compressed once.
- New servers start in survival instead of creative. To change it, write `game_mode = "creative"` in `config.toml`.
- An empty server, or one where players stand still, uses less of the processor.

These numbers come from simulated players on Windows. We have not measured them on Linux.

**If you update from 0.0.1**

Replace the program. Your worlds and plugins stay as they are. If your `config.toml` does not have `game_mode`, new players now start in survival. Files that come from xo, the old name of meow, are no longer converted.

The [guide](https://github.com/iqox/meow/blob/main/docs/README.md) explains how to start.

Check your download with `SHA256SUMS`. License: MIT.
