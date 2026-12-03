//! Writes a small valid FEATURES IR image for wasm loader smoke checks.
//!
//!   cargo run -p gaius-worldgen-wasm --example example_features_ir -- <out.gfir>

use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: example_features_ir <out.gfir>")?;
    let bytes = gaius_worldgen::features::example::empty()?.encode()?;
    fs::write(&path, &bytes)?;
    println!("{} {} bytes", path.display(), bytes.len());
    Ok(())
}
