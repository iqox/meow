# Editor setup

In every editor, start with `use meow::*;` at the top of the Rust file.
Insert a template at the top level, outside any existing function.

## Sublime Text

1. Choose **Browse Packages** from the **Preferences** menu.
2. Copy `meow.sublime-completions` from this folder into `User` in the folder
   that opens.
3. Open a Rust file. Type `event` or `command`, then press Ctrl+Space to
   open completions. If you already wrote `#[event]`, type the event
   name alone on the next line and choose the suggestion with no attribute.

## RustRover

1. Close RustRover and open its configuration directory. On Windows it is
   usually `%APPDATA%/JetBrains/RustRover<version>`. On macOS it is
   `~/Library/Application Support/JetBrains/RustRover<version>`. On Linux it
   is `~/.config/JetBrains/RustRover<version>`.
2. Copy `meow.xml` from this folder into the configuration directory's
   `templates` subfolder. Create the subfolder if needed. If you use Settings
   Sync for live templates, use `settingsSync/templates` instead.
3. Open RustRover. In **Settings**, open **Editor**, then **Live Templates**
   and look for the **meow** group. In a Rust file, choose **Insert Live Template**
   from the **Code** menu or type an abbreviation such as `event_join` or `command`
   and press Tab. After `#[event]`, type `join` and press Tab.
