//! WP6S integration tests: the write-stage kernel on committed deep dark frames, against the JVM reference diffs of the same
//! frames (`FeaturesFakeKernel263`: the vanilla feature code on the same snapshot, with the oracle's skip list, which no longer
//! contains `sculk_patch_deep_dark`).

use gaius_worldgen::features::exec::diff::{canonical_text, parse_diff, validate_diff, ParsedSection};
use gaius_worldgen::features::exec::kernel::{Kernel, Mode};
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

const WP3: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp3");
const WP6S: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp6s");
const FRAMES: [&str; 5] = [
    "12345--41-2",
    "12345--42-2",
    "8675309--43-37",
    "90210--1-0",
    "99-20--59",
];

fn env() -> ExecEnv {
    let image = std::fs::read(format!("{WP3}/gfir-26.3.bin")).unwrap();
    gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, "WP6S execution fixture");
    let mut env = ExecEnv::new(FeatureIr::decode_complete(&image).unwrap()).unwrap();
    // the JVM reference diffs were made with only the WP4 types and the sculk package executing
    env.retain_feature_types(&[
        "ore",
        "scattered_ore",
        "disk",
        "spring_feature",
        "sculk_patch",
        "sequence",
    ]);
    env
}

#[test]
fn kernel_diffs_equal_the_jvm_reference_diffs_of_the_deep_dark_frames() {
    let env = env();
    let mut kernel = Kernel::new(&env);
    let (mut voxels, mut whole, mut sculk_jobs) = (0usize, 0usize, 0usize);
    for name in FRAMES {
        let frame = std::fs::read(format!("{WP6S}/frame-{name}.fsn1")).unwrap();
        let reference = std::fs::read(format!("{WP6S}/frame-{name}.fdf1")).unwrap();
        validate_diff(&reference).unwrap();
        let out = kernel.run(&frame, Mode::Partial, true).unwrap();
        validate_diff(&out.diff).unwrap();
        let want = canonical_text(&reference).unwrap();
        let got = canonical_text(&out.diff).unwrap();
        if want != got {
            let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
            let at = w
                .iter()
                .zip(&g)
                .position(|(a, b)| a != b)
                .unwrap_or(w.len().min(g.len()));
            panic!(
                "{name}: first differing line {at}:\n  java: {:.300}\n  rust: {:.300}",
                w.get(at).unwrap_or(&"<end>"),
                g.get(at).unwrap_or(&"<end>")
            );
        }
        // the sculk program ran in this job and wrote
        let seg = out
            .trace
            .segments
            .iter()
            .find(|s| s.name == "minecraft:sculk_patch_deep_dark")
            .unwrap_or_else(|| panic!("{name}: no sculk segment"));
        assert!(seg.writes > 100, "{name}: {} sculk writes", seg.writes);
        sculk_jobs += 1;
        let d = parse_diff(&reference).unwrap();
        for c in &d.chunks {
            for (_, s) in &c.sections {
                match s {
                    ParsedSection::Voxels(v) => voxels += v.len(),
                    ParsedSection::Whole(_) | ParsedSection::Uniform(_) => whole += 1,
                }
            }
        }
    }
    assert_eq!(sculk_jobs, FRAMES.len());
    assert!(voxels > 5000, "{voxels} voxels, {whole} whole sections");
}

#[test]
fn the_sculk_sequence_is_implemented_but_strict_mode_still_needs_the_other_features() {
    let env = env();
    let mut kernel = Kernel::new(&env);
    let frame = std::fs::read(format!("{WP6S}/frame-12345--41-2.fsn1")).unwrap();
    // trees, vegetation and the rest are missing: the whole chunk declines in strict mode, sculk or not
    assert!(kernel.run(&frame, Mode::Strict, false).is_err());
    let missing = kernel.missing_types(&frame).unwrap();
    assert!(!missing.contains_key("sculk_patch"), "{missing:?}");
    assert!(!missing.is_empty(), "{missing:?}");
}
