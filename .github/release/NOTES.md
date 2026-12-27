The server for Minecraft: Bedrock Edition 1.26.70 (protocol 2259). It runs without Rust.

**New**

- Worlds are now normal Minecraft folders, with `level.dat` and `db`, instead of `.redb` files. The server converts yours the first time it starts and keeps the old file with `.old` at the end of its name. Make a copy of your server before you update.
- You can copy a world of Minecraft 1.18 or newer into the folder `worlds`. A world of xo uses the same format, but opening one in the game is not tested yet.
- `folder` replaces `file` in the settings of a world. Your present settings still work.

**Fixed**

- A player who is kicked or refused always sees the reason.
- Arrows share the 10-tick wait with other hits, so the three arrows of Multishot no longer hurt three times.
- Removing a plugin also removes its combat rules, scoreboards, and names. Plugins can turn them off with `set_combat(None)`, `hide_health_below_names()`, and `hide_scores_in_list()`.
- The reason of a failure is also in the log files, not only in the window.
- A stranger can make the server unpack 2 MB at most before login, instead of 8 MB.
- A renamed item keeps its name in the answers of the inventory.
- A file in `plugins` that is not a plugin is explained in plain words.

To update, replace the program and keep your files. Plugins made for v0.0.1 still work.

Check your download with `SHA256SUMS`. License: MIT.
