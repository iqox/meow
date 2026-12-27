# Worlds and Copies

The **main world** is called `main`. Its file is `worlds/main.redb`, and it also keeps the players. A new world is flat, unless `configuration.toml` names another generator.

### Why a world is one file

Minecraft keeps a world in a folder with `level.dat` and a database of many files. xo keeps it in one `.redb` file. If the power goes out in the middle of a save, the file still has the last complete one, and a backup or a move is one file. xo can [read the worlds of Minecraft](#import-a-minecraft-world), but it does not write that format.

## More worlds

Type these in the game as an operator, or in the server window without `/`.

| Command | What it does |
| --- | --- |
| `/world list` | Shows the open worlds and their players |
| `/world create <name>` | Makes a world in the folder `worlds`, flat unless `configuration.toml` says otherwise |
| `/world tp <name> [player]` | Sends you, or a player, to a world |
| `/world unload <name>` | Saves and closes a world. Its players go to `main` |
| `/world load <name>` | Opens a closed world |

A name has 1 to 32 characters: small letters `a` to `z`, digits, `-`, and `_`.

Every world in the folder `worlds` opens when the server starts. It uses the game mode of the main world, unless [`configuration.toml`](settings.md) says another one.

Players keep their items when they change world. When they join again, they return to the world they left.

## The land of a world

The land is flat unless a world names another generator. xo brings `terrain`, with mountains, seas, forests, deserts, and snow. This gives the world `arena` mountains:

```toml
[[worlds]]
name = "arena"
generator = "terrain"
seed = 1234
```

- The world file remembers the name, the seed, and the version of its generator. If you remove the lines from `configuration.toml`, the land stays the same.
- If the name is not one that xo knows, the world does not open, so flat land never appears in the middle of the mountains.
- Only the places that somebody changed are saved. If you write another generator or seed, or a new version of xo changes how it works, those places stay as they were and everything around them is new, with cliffs at the borders. The server warns you in the log. To undo it, write the old values again.
- To start again with other land, stop the server and move the world file away.

## Copies

A copy is a temporary world for one match, for example `arena#3`. A plugin makes it from the world `arena`, so every match starts with a clean map. A copy has the generator and the seed of its world, and lives only in memory: it is never saved.

You can visit a copy with `/world tp arena#3` and close it with `/world unload arena#3`. The limit is `max_copies` in `configuration.toml`. To make copies in your own game, read [Plugins](plugins.md).

## Import a Minecraft world

You can copy a world saved by Minecraft 1.18 or newer. Close the world in the game, stop the server, and give the folder that has `level.dat`:

```sh
cargo run --release -- import "path/to/world"
```

With a downloaded server, type `xo import "path/to/world"` (`./xo` on Linux).

The original is not changed. The copy becomes the main world, so the command stops if that world file already exists. Add a name at the end to import it as another world:

```sh
cargo run --release -- import "path/to/world" arena
```

Player inventories, mobs, the Nether, and the End are not imported. A world cannot be exported back to the game.
