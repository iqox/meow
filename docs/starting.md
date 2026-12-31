# Starting a Server

`meow` works with Minecraft: Bedrock Edition **1.26.70** only. A player with another version cannot join.

There are three ways to run it.

| Way | You need |
| --- | --- |
| Download | Nothing |
| From source | Git, Rust, a C compiler |
| Docker | Docker |

All of them can use [plugins](plugins.md).

## Download

1. Open the [latest version](https://github.com/iqox/meow/releases/latest) and download the file for your computer: `windows-x64.zip`, `linux-x64.tar.gz`, or `linux-arm64.tar.gz`.
2. Unpack it.
3. On Windows, run `meow.exe`. On Linux, open a terminal in the folder and type `./meow`.
4. The server creates its files and the folder `plugins`. To add a plugin, put its `.wasm` file there and type `reload`.

The file `SHA256SUMS` lets you check that the download is complete. Windows may warn you, because the program is not signed.

## From source

1. Install [Git](https://git-scm.com) and [Rust](https://rustup.rs) 1.100 or newer.
2. Install a C compiler: the Visual Studio C++ Build Tools on Windows, or `gcc` or `clang` on Linux.
3. Type:

```sh
git clone https://github.com/iqox/meow
cd meow
cargo run --release
```

The first build takes several minutes.

## Docker

Build the image in the source folder:

```sh
docker build -t meow .
```

On Linux, use the network of the computer. This is the easiest way for both connection types to work:

```sh
docker run -dit --name meow --network host -v meow-data:/data --stop-timeout 30 meow
```

On Docker Desktop, or if you cannot use `--network host`, open only UDP so the game connects with RakNet:

```sh
docker run -dit --name meow -p 19132:19132/udp -v meow-data:/data --stop-timeout 30 meow
```

To use NetherNet without `--network host`, set `public_address` and `peer_ports` (for example `"20000-20099"`) in `config.toml`, and publish TCP `19132`, UDP `19132`, and that UDP port range with `-p`. Do not open TCP `19132` without setting `public_address`, or the server would give the player an address inside Docker that cannot be reached.

- `-v meow-data:/data` keeps the settings and worlds. If you use a folder of your computer instead, give it to user `10001`: `sudo chown 10001:10001 myfolder`.
- `docker logs meow` shows the log.
- `docker attach meow` lets you type commands. Leave with `Ctrl+P` and then `Ctrl+Q`. `Ctrl+C` stops the server.
- `docker stop meow` saves the world and stops.

## Update to a newer version

Your worlds, players, settings, and plugins are not part of the program, so an update does not touch them.

1. Type `backup now`, wait for `finished`, and then `stop`.
2. Get the new version:
   - Download: unpack it and replace only the program, `meow.exe` or `meow`.
   - From source: type `git pull` in the folder of `meow`.
   - Docker: type `git pull`, build the image again, `docker rm meow`, and start it with the same `docker run`. The volume keeps everything.
3. Start the server and read the first lines. They say if a [plugin](plugins.md) could not be used.

`meow` was called `xo` before its version 0.0.1. If your server comes from `xo` 0.0.2 or older, the first start turns each `.redb` world into a Minecraft folder, and keeps the file with `.old` at the end of its name. The settings are renamed to `config.toml` by themselves: older versions called them `configuration.toml` or `xo.toml`. What the plugins saved moves from `data.redb` to readable files in `plugin_data`, the old file is kept as `data.redb.old`, and the options of each plugin move from `config/<plugin>.toml` to `plugin_data/<plugin>/config.toml`. You do not have to change your settings. See [worlds](worlds.md#a-world-is-a-minecraft-folder).

New options do not appear in your `config.toml`: they use their defaults, and [settings](settings.md) lists them. To go back, use the old program with the backup, because an older version may not open a world that a newer one has saved.

## Join

The server is ready when it prints `nethernet signaling listening`. In Minecraft, add a server with the address of the computer and port `19132`.

The server needs the internet so players can join, because it downloads the keys that check Xbox accounts.

Press `Ctrl+C` to save the world and stop.

Next: [settings](settings.md), [operators and commands](commands.md), [plugins](plugins.md).
