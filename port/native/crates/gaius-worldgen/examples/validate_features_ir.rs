//! Parses a baked FEATURES image and verifies its canonical Rust round trip.
//!
//!   cargo run --offline -p gaius-worldgen --example validate_features_ir -- <features.gfir> [--types]
//!
//! `--types` prints the closure types as comma separated `kind:name` entries (the exec-list syntax of the
//! Java coverage verdict) instead of the summary line; `--behaviour` prints the FMET behaviour rows
//! (`class flags canSurvive updateShape used closure`, one per line).

use std::error::Error;
use std::io;
use std::path::PathBuf;

use gaius_worldgen::features::coverage::is_parse_supported;
use gaius_worldgen::features::ir::FeatureIr;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .map(PathBuf::from)
        .ok_or("usage: validate_features_ir <features.gfir> [--types]")?;
    let flag = args.next();
    let print_types = flag.as_ref().is_some_and(|flag| flag == "--types");
    let print_behaviour = flag.as_ref().is_some_and(|flag| flag == "--behaviour");
    let bytes = std::fs::read(&path)?;
    let decoded = FeatureIr::decode_complete(&bytes)?;
    let encoded = decoded.image.encode()?;
    if encoded != bytes {
        return Err(io::Error::other("decoded GFIR did not re-encode byte-identically").into());
    }
    if print_behaviour {
        for row in &decoded.metadata.behavior_classes {
            println!(
                "{} flags={:#x} canSurvive={} updateShape={} used={} closure={}",
                row.name,
                row.flags,
                u8::from(row.overrides_can_survive()),
                u8::from(row.overrides_update_shape()),
                u8::from(row.is_used()),
                u8::from(row.closure_relevant())
            );
        }
        return Ok(());
    }
    if print_types {
        let list: Vec<String> = decoded
            .reachable_types
            .iter()
            .map(|type_ref| format!("{}:{}", type_ref.kind.as_str(), type_ref.name))
            .collect();
        println!("{}", list.join(","));
        return Ok(());
    }
    let unknown: Vec<_> = decoded
        .reachable_types
        .iter()
        .filter(|type_ref| !is_parse_supported(type_ref.kind, &type_ref.name))
        .map(|type_ref| format!("{}:{}", type_ref.kind.as_str(), type_ref.name))
        .collect();
    println!(
        "GFIR ok bytes={} placed={} configured={} biomes={} states={} tags={} types={} parseUnsupported={}",
        bytes.len(),
        decoded.programs.placed_count(),
        decoded.programs.nodes.len() - decoded.programs.placed_count(),
        decoded.biomes.biomes.len(),
        decoded.blocks.states.len(),
        decoded.tags.tags.len(),
        decoded.reachable_types.len(),
        unknown.join(",")
    );
    Ok(())
}
