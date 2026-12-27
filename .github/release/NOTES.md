The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**Fixed**

- In some worlds brought from Minecraft, a thing that was already deleted could come back. If you use worlds from the game, please update.
- A world whose files have no numbers left is refused with a clear message, and its files stay as they are.
- When a plugin stops or is removed, the camera scenes, sidebars, boss bars, and names of the other plugins stay.
- Blocks that a plugin fills far away are no longer lost when another plugin releases the same zone.
- The guide explains `listen_address`, the address where the server listens.

To update, replace the program and keep your files. If you come from v0.0.2 or older, make a copy of your server first: v0.1.0 changed worlds from `.redb` files to Minecraft folders, and the server converts yours the first time it starts.

Plugins made for v0.0.1 still work. Opening a world of xo in the game is not tested yet.

Check your download with `SHA256SUMS`. License: MIT.
