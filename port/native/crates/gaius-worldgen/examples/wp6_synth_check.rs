//! Replays a generic synthetic JVM set: `wp6_synth_check <gfir> <cases> <results> <frames dir>`; exits 1 on a mismatch
//! or on a configuration that Rust accepts despite a JVM rejection.
#[path = "../tests/wp6_synth_replay/mod.rs"]
mod replay;

use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let image = std::fs::read(&a[1]).unwrap();
    gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, &a[1]);
    let env = ExecEnv::new(FeatureIr::decode_complete(&image).unwrap()).unwrap();
    let cases = std::fs::read_to_string(&a[2]).unwrap();
    let results = std::fs::read_to_string(&a[3]).unwrap();
    let report = replay::replay(&env, &cases, &results, &[std::path::Path::new(&a[4])]);
    report.print();
    for m in report.mismatches.iter().take(30) {
        println!("MISMATCH {m}");
    }
    for m in report.declined_cases.iter().take(
        std::env::var("SHOW_DECLINED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    ) {
        println!("DECLINED {m}");
    }
    for m in report.accepted_invalid.iter().take(30) {
        println!("ACCEPTED_INVALID {m}");
    }
    if !report.mismatches.is_empty() || !report.accepted_invalid.is_empty() {
        std::process::exit(1);
    }
}
