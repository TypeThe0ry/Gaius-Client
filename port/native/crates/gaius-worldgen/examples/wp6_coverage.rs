//! Strict-mode coverage of a frame directory with feature types assumed implemented (a simulation: nested features of
//! the assumed types compile to no-ops, top-level ones are filtered from the missing set).
//!   cargo run --offline --release -p gaius-worldgen --example wp6_coverage -- <gfir> <frames dir> [type,type,...]
use std::collections::{BTreeMap, BTreeSet};

use gaius_worldgen::features::exec::kernel::Kernel;
use gaius_worldgen::features::exec::veg::nested::simulate_supported;
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let assumed: Vec<&str> = args
        .get(3)
        .map(|s| s.split(',').filter(|t| !t.is_empty()).collect())
        .unwrap_or_default();
    simulate_supported(&assumed);
    let image = FeatureIr::decode_complete(&std::fs::read(&args[1]).unwrap()).unwrap();
    let env = ExecEnv::new(image).unwrap();
    let mut kernel = Kernel::new(&env);
    let mut paths: Vec<_> = std::fs::read_dir(&args[2])
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    paths.sort();
    let (mut total, mut full) = (0usize, 0usize);
    let mut needs: BTreeMap<String, usize> = BTreeMap::new();
    for p in paths {
        let m: BTreeSet<String> = kernel
            .missing_types(&std::fs::read(&p).unwrap())
            .unwrap()
            .into_keys()
            .filter(|t| !assumed.contains(&t.as_str()))
            .collect();
        total += 1;
        if m.is_empty() {
            full += 1;
        }
        for t in m {
            *needs.entry(t).or_default() += 1;
        }
    }
    println!(
        "COVERAGE assumed=[{}] chunks={total} fullySupported={full} ({:.1}%)",
        assumed.join(","),
        100.0 * full as f64 / total.max(1) as f64
    );
    for (t, n) in needs {
        println!(
            "  needs {t}: {n} chunks ({:.1}%)",
            100.0 * n as f64 / total.max(1) as f64
        );
    }
}
