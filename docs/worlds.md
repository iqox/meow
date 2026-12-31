# Worlds and Copies

The **default world** is called `world`. Its folder is `worlds/world`, and it also keeps the players. A new world is flat.

Before version 0.0.1 of meow it was called `main`. The server gives the folder `worlds/main` its new name the first time it starts. If you already had another world called `world`, give that one another name before. If you put back `worlds/main` from an old backup, call it `worlds/world`.

### A world is a Minecraft folder

meow keeps each world as Minecraft does: a folder with `level.dat` and a database inside `db`. If the power goes out in the middle of a save, the world still has the last complete one.

- Stop the server before you copy, move, or open one of these folders, or use `backup now` and take the copy.
- To see a world of meow in the game, copy its folder into `minecraftWorlds`. The format is the same, but this is not tested yet. Land that nobody changed is made by the game there, so it can look different. The players of meow and what the plugins save do not appear.
- Up to version 0.0.2 of `xo`, the old name of `meow`, a world was one `.redb` file. The server turns each one into a folder the first time, and keeps the file with `.old` at the end of its name. Delete it when you have seen that the world is fine.

## More worlds

Type these in the game as an operator, or in the server window without `/`.

| Command | What it does |
| --- | --- |
| `/world list` | Shows the open worlds and their players |
| `/world create <name>` | Makes a world in the folder `worlds`, with flat land |
| `/world tp <name> [player]` | Sends you, or a player, to a world |
| `/world unload <name>` | Saves and closes a world. Its players go to `world` |
| `/world load <name>` | Opens a closed world |

A name has 1 to 32 characters: small letters `a` to `z`, digits, `-`, and `_`.

Every world in the folder `worlds` opens when the server starts. It uses the game mode of the default world, unless [`config.toml`](settings.md) says another one.

Players keep their items when they change world. When they join again, they return to the world they left.

## The land of a world

The land of meow is flat. An imported world keeps its own land, and flat land appears around it.

- Only the places that somebody changed are saved. The rest is made again each time.
- Older versions had a generator called `terrain`, with mountains and seas. A world that used it does not open by itself, so flat land never appears in the middle of the mountains without warning. To open it anyway, write `generator = "flat"` for that world in `config.toml`: the places that players changed stay as they were, and everything around them becomes flat.

## Copies

A copy is a temporary world for one match, for example `arena#3`. A plugin makes it from the world `arena`, so every match starts with a clean map. A copy has the generator and the seed of its world, and lives only in memory: it is never saved.

You can visit a copy with `/world tp arena#3` and close it with `/world unload arena#3`. The limit is `max_copies` in `config.toml`. To make copies in your own game, read [Plugins](plugins.md).

## Import a Minecraft world

You can copy a world saved by Minecraft 1.18 or newer. Close the world in the game, stop the server, and give the folder that has `level.dat`:

```sh
cargo run --release -- import "path/to/world"
```

With a downloaded server, type `meow import "path/to/world"` (`./meow` on Linux).

The original is not changed. The copy becomes the default world, so the command stops if that world already exists. Add a name at the end to import it as another world:

```sh
cargo run --release -- import "path/to/world" arena
```

Creatures, player inventories, the Nether, and the End are not used by meow. The copy keeps them, but meow does not change them.

You can also copy the folder into `worlds` yourself, with a name such as `arena`. The command is better the first time, because it tells you which blocks or places meow cannot read.
