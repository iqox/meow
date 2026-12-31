# Your first meow plugin

This starter welcomes players, answers `ping` in chat and adds the `/heal`
command. Open this folder in an editor and read `src/lib.rs`. Change
`"Pong!"` to your own text to see how it works.

## Build on your computer

1. Install Rust using [rustup](https://rustup.rs/) and open a terminal in this folder.
2. Run `rustup target add wasm32-wasip1`.
3. Run `cargo build --release --target wasm32-wasip1`.
4. Open `target/wasm32-wasip1/release/` and copy the plugin's `.wasm` file to
   your meow server's `plugins/` folder. Use hyphens in the file name if Cargo
   used underscores.
5. Start meow, or type `reload` in the console of a running server. Join, type
   `ping` in chat and try `/heal 5`.

## Use the starter on GitHub

Choose **Use this template** and **Create a new repository**. After a push,
open **Actions**, choose the successful build and download **meow-plugin** from
**Artifacts**. Unzip it and copy the `.wasm` file as in step 4 above.

## Get suggestions in your editor

Open the whole plugin folder in VS Code and accept the rust-analyzer
recommendation. At the top level of a Rust file, type `event` or `command`
and press Ctrl+Space. If you already wrote `#[event]`, type the event name
alone on the next line, without `fn`, and choose the suggestion with no
attribute. See [other editors](editors/README.md) for Sublime Text and RustRover.

To build with a newer meow, change `tag` in `Cargo.toml` to its version. The
[plugin guide](https://github.com/iqox/meow/blob/main/docs/plugins.md) has more examples.
