# Worlds and Copies

The **main world** is called `main`. Its folder is `worlds/main`, and it also keeps the players. A new world is flat, unless `config.toml` names another generator.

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
| `/world create <name>` | Makes a world in the folder `worlds`, flat unless `config.toml` says otherwise |
| `/world tp <name> [player]` | Sends you, or a player, to a world |
| `/world unload <name>` | Saves and closes a world. Its players go to `main` |
| `/world load <name>` | Opens a closed world |

A name has 1 to 32 characters: small letters `a` to `z`, digits, `-`, and `_`.

Every world in the folder `worlds` opens when the server starts. It uses the game mode of the main world, unless [`config.toml`](settings.md) says another one.

Players keep their items when they change world. When they join again, they return to the world they left.

## The land of a world

The land is flat unless a world names another generator. meow brings `terrain`, with mountains, seas, forests, deserts, and snow. This gives the world `arena` mountains:

```toml
[[worlds]]
name = "arena"
generator = "terrain"
seed = 1234
```

- The world remembers the name, the seed, and the version of its generator. If you remove the lines from `config.toml`, the land stays the same.
- If the name is not one that meow knows, the world does not open, so flat land never appears in the middle of the mountains.
- Only the places that somebody changed are saved. If you write another generator or seed, or a new version of meow changes how it works, those places stay as they were and everything around them is new, with cliffs at the borders. The server warns you in the log. To undo it, write the old values again.
- To start again with other land, stop the server and move the folder of the world away.

## Copies

A copy is a temporary world for one match, for example `arena#3`. A plugin makes it from the world `arena`, so every match starts with a clean map. A copy has the generator and the seed of its world, and lives only in memory: it is never saved.

You can visit a copy with `/world tp arena#3` and close it with `/world unload arena#3`. The limit is `max_copies` in `config.toml`. To make copies in your own game, read [Plugins](plugins.md).

## Import a Minecraft world

You can copy a world saved by Minecraft 1.18 or newer. Close the world in the game, stop the server, and give the folder that has `level.dat`:

```sh
cargo run --release -- import "path/to/world"
```

With a downloaded server, type `meow import "path/to/world"` (`./meow` on Linux).

The original is not changed. The copy becomes the main world, so the command stops if that world already exists. Add a name at the end to import it as another world:

```sh
cargo run --release -- import "path/to/world" arena
```

Creatures of the imported world keep their place. Player inventories, the Nether, and the End are not used by meow. The copy keeps them, but meow does not change them.

You can also copy the folder into `worlds` yourself, with a name such as `arena`. The command is better the first time, because it tells you which blocks or places meow cannot read.
