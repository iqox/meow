# Common Problems

Read the last lines of the server window first. The server usually says what is wrong.

## It does not build

- `cargo` is not found: install [Rust](https://rustup.rs) and open a new terminal.
- A linker or C compiler is missing: install the Visual Studio C++ Build Tools on Windows, or `gcc` or `clang` on Linux.
- The Rust version is too old: type `rustup update`.

## It does not start

- The message names an option of `configuration.toml`: fix that option. See [settings](settings.md).
- `port 19132 is used by another program`: another server or another copy of `xo` uses the port. Close it, or change `port`.
- `Database already open`: another copy of `xo` is running in this same folder. Close it first.
- `cannot find the path specified`: `file` in `[world]` names a drive or a folder that does not exist. Write folders with `/`.
- `TOML parse error`: the line and the mark `^` show the place. Texts go between quotes, and numbers, `true`, and `false` without them.
- The allowlist needs `xbox_auth = true`: turn `xbox_auth` on, or set `allowlist_enabled = false` in `access.toml`.
- A plugin is not used: its file must end in `.wasm` and be in the folder `plugins`. The log says why a plugin was refused.

## Players cannot join

- Check the game version: only 1.26.70 works.
- The server needs the internet to check Xbox accounts.
- Open port `19132`, TCP and UDP, in the firewall.
- Without `peer_ports`, NetherNet uses one random UDP port for each player. Allow the `xo` program in the firewall, or set `peer_ports` in `configuration.toml` and open those UDP ports.
- From the internet, behind a home router: set `public_address` in `configuration.toml` to your public IP address (not a domain name) and `peer_ports` to a small range such as `"20000-20099"`. Forward TCP `19132`, UDP `19132`, and those UDP ports to this computer. Friends on your home network keep working as before. Or forward only UDP `19132`, so the game uses RakNet.
- Many players behind one address, or a proxy: raise `max_connections_per_address`.
- The player is banned or not on the allowlist: see [commands](commands.md).

## Commands

- `op` fails: the player must be connected, and `xbox_auth` must be `true`.
- You cannot type commands in Docker: start it with `-dit` and use `docker attach xo`.

## Still stuck?

Ask on [Discord](https://discord.gg/Fqr6gmwGcE) or open an [issue](https://github.com/iqox/xo/issues). Include the log and your system. Remove names and addresses you do not want to share, and never send `nethernet_identity.key`.
