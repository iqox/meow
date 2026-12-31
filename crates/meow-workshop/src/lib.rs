#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod editors;
mod error;
mod make;

use std::ffi::{OsStr, OsString};
use std::path::Path;

pub use error::WorkshopError;
pub use make::{build_plugin, create_plugin};

pub fn is_asked(arguments: &[OsString]) -> bool {
    let action = arguments.first().and_then(|action| action.to_str());
    matches!(action, Some("new" | "build"))
}

pub fn work(arguments: &[OsString]) -> Result<(), WorkshopError> {
    let [action, name] = arguments else {
        return Err(WorkshopError::NoPluginName);
    };
    let place = Path::new(".");
    if action == OsStr::new("new") {
        let name = name.to_string_lossy();
        create_plugin(place, &name)?;
        tracing::info!(
            "the plugin is in the folder `{name}`: change src/lib.rs, then `meow build {name}`"
        );
    } else {
        let file = build_plugin(place, Path::new(name))?;
        let file = file.display();
        tracing::info!("{file} is ready: write `reload` in the server to use it");
    }
    Ok(())
}
