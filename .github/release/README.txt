meow - a Minecraft: Bedrock Edition server base
For Minecraft 1.26.70 (protocol 2259) only.

The server does not need Rust or any other tool.

Start it
  Windows: open this folder and run meow.exe
  Linux:   open a terminal in this folder and type ./meow

The server creates its files (config.toml, the world, and so on) in the folder
you start it from. Players need port 19132, TCP and UDP. Press Ctrl+C to
save the world and stop.

Games and features (plugins)
  The server creates the folder "plugins" the first time it starts. Put
  the .wasm file of a plugin there and type "reload". To make your own
  plugin you need Rust:
  https://github.com/iqox/meow/blob/main/docs/plugins.md

Guides: https://github.com/iqox/meow/tree/main/docs
Keep nethernet_identity.key private.
