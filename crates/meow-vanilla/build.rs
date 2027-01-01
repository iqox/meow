#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::DeflateEncoder;

const BLOCK_STATES: &str = "data/block_states.nbt";

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed={BLOCK_STATES}");
    let folder = env::var_os("OUT_DIR").ok_or(io::ErrorKind::NotFound)?;
    let packed = File::create(PathBuf::from(folder).join("block_states.deflate"))?;
    let mut encoder = DeflateEncoder::new(packed, Compression::best());
    encoder.write_all(&fs::read(BLOCK_STATES)?)?;
    encoder.finish()?;
    Ok(())
}
