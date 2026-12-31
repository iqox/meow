use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum WorkshopError {
    #[error("{path}: {source}")]
    File { path: PathBuf, source: io::Error },
    #[error("Rust is needed to build plugins, but `{cargo}` did not start: {source}")]
    NoCargo { cargo: String, source: io::Error },
    #[error(
        "`{0}` cannot be the name of a plugin: start with a letter and use only a-z, 0-9 and `-`"
    )]
    InvalidPluginName(String),
    #[error("`{0}` has no Cargo.toml, write the folder of a plugin")]
    NoPlugin(PathBuf),
    #[error(
        "the plugin was not built: the reason is above. If it says that `wasm32-wasip1` is not installed, run `rustup target add wasm32-wasip1`"
    )]
    PluginNotBuilt,
    #[error("the plugin was built, but meow cannot use it: {0}")]
    UnusablePlugin(#[from] meow_plugins::PluginError),
    #[error("write `new` or `build`, and then the name of the plugin")]
    NoPluginName,
}
