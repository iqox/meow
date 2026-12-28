The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**New**

- The game now completes the words of a plugin command. List them in an enum with `#[derive(Choice)]` and use it as a parameter: the player sees them while typing, and any other word is refused. See the guide of plugins.
- `/effect` has one more optional value, `hideParticles`: `/effect Alex speed 30 1 true` gives the effect without its particles.

**Before you update**

Type `backup now`, stop the server, and replace the program.

Compiled plugins still work without changes. To complete the words of a command, change its text parameter to an enum and compile the plugin again. A plugin with such a command needs v0.3.0 or newer.

If you come from v0.1.1 or older, read the [notes of v0.2.0](https://github.com/iqox/xo/releases/tag/v0.2.0) first: the settings file and the saved data of plugins changed.

Check your download with `SHA256SUMS`. License: MIT.
