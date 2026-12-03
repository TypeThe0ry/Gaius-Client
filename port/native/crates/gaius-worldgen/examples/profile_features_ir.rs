//! Times each decode phase of a baked FEATURES image (native; the wasm total is measured separately).
//!
//!   cargo run --release --offline -p gaius-worldgen --example profile_features_ir -- <features.gfir> [rounds]

use std::error::Error;
use std::time::Instant;

use gaius_worldgen::features::biomes::{BiomeTable, FeatureSequence};
use gaius_worldgen::features::blocks::{BlockTable, DecodeBudget};
use gaius_worldgen::features::coverage::FeatureMetadata;
use gaius_worldgen::features::ir::{
    FeatureIr, TAG_BIOMES, TAG_BLOCKS, TAG_METADATA, TAG_PROGRAM, TAG_SEQUENCE, TAG_TAGS,
};
use gaius_worldgen::features::program::ProgramTable;
use gaius_worldgen::features::tags::TagTable;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .ok_or("usage: profile_features_ir <features.gfir> [rounds]")?;
    let rounds: usize = args.next().map_or(Ok(5), |value| value.to_string_lossy().parse())?;
    let bytes = std::fs::read(&path)?;
    for round in 0..rounds {
        let mut marks: Vec<(&str, f64)> = Vec::new();
        let mut last = Instant::now();
        let mut mark = |name: &'static str, marks: &mut Vec<(&str, f64)>| {
            let now = Instant::now();
            marks.push((name, now.duration_since(last).as_secs_f64() * 1e3));
            last = now;
        };
        let mut budget = DecodeBudget::default();
        let image = FeatureIr::decode(&bytes)?;
        mark("container+STRS", &mut marks);
        let strings = image.strings()?;
        mark("STRS again", &mut marks);
        let blocks = BlockTable::decode_with_budget(image.section(TAG_BLOCKS).ok_or("FBLK")?, &strings, &mut budget)?;
        mark("FBLK", &mut marks);
        let tags = TagTable::decode_with_budget(
            image.section(TAG_TAGS).ok_or("FTAG")?,
            &strings,
            blocks.blocks.len(),
            &mut budget,
        )?;
        mark("FTAG", &mut marks);
        let sequence = FeatureSequence::decode_with_budget(image.section(TAG_SEQUENCE).ok_or("FSEQ")?, &mut budget)?;
        let programs =
            ProgramTable::decode_with_budget(image.section(TAG_PROGRAM).ok_or("FPRG")?, &strings, &mut budget)?;
        mark("FSEQ+FPRG", &mut marks);
        let biomes = BiomeTable::decode_with_budget(
            image.section(TAG_BIOMES).ok_or("FBIO")?,
            &strings,
            &sequence,
            programs.placed_count(),
            &mut budget,
        )?;
        mark("FBIO", &mut marks);
        let metadata =
            FeatureMetadata::decode_with_budget(image.section(TAG_METADATA).ok_or("FMET")?, &strings, &mut budget)?;
        mark("FMET", &mut marks);
        let types = programs.reachable_types(&mut budget)?;
        mark("closure types", &mut marks);
        programs.check_references()?;
        mark("references", &mut marks);
        let complete = FeatureIr::decode_complete(&bytes)?;
        mark("decode_complete (all)", &mut marks);
        let line: Vec<String> = marks.iter().map(|(name, ms)| format!("{name}={ms:.2}ms")).collect();
        println!(
            "round {round}: {} (blocks={} states={} tags={} programs={} biomes={} types={} meta={} complete={} budget={}KiB)",
            line.join(" "),
            blocks.blocks.len(),
            blocks.states.len(),
            tags.tags.len(),
            programs.nodes.len(),
            biomes.biomes.len(),
            types.len(),
            metadata.closure_types.len(),
            complete.programs.nodes.len(),
            budget.used() / 1024
        );
    }
    Ok(())
}
