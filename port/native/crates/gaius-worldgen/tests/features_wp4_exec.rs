//! WP4 integration tests of the write-stage kernel on committed frames and the JVM reference diffs of the same frames
//! (`FeaturesFakeKernel263`: the vanilla feature code on the same snapshot, with the oracle's skip list).

use gaius_worldgen::features::exec::diff::{canonical_text, parse_diff, validate_diff, ParsedSection};
use gaius_worldgen::features::exec::kernel::{Kernel, Mode};
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

const WP3: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp3");
const WP4: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp4");
const FRAMES: [&str; 3] = ["99--54-41", "20260930-6--1", "31337-301--196"];

fn env() -> ExecEnv {
    let image = std::fs::read(format!("{WP3}/gfir-26.3.bin")).unwrap();
    gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, "WP4 execution fixture");
    let mut env = ExecEnv::new(FeatureIr::decode_complete(&image).unwrap()).unwrap();
    // the JVM reference diffs were made with only the four WP4 feature types executing
    env.retain_feature_types(&["ore", "scattered_ore", "disk", "spring_feature"]);
    env
}

#[test]
fn kernel_diffs_equal_the_jvm_reference_diffs_of_the_fixture_frames() {
    let env = env();
    let mut kernel = Kernel::new(&env);
    let (mut voxels, mut whole, mut ticks, mut marks) = (0, 0, 0, 0);
    for name in FRAMES {
        let frame = std::fs::read(format!("{WP4}/frame-{name}.fsn1")).unwrap();
        let reference = std::fs::read(format!("{WP4}/frame-{name}.fdf1")).unwrap();
        validate_diff(&reference).unwrap();
        let out = kernel.run(&frame, Mode::Partial, false).unwrap();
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
        let d = parse_diff(&reference).unwrap();
        for c in &d.chunks {
            ticks += c.fluid_ticks.len() + c.block_ticks.len();
            marks += c.post.len();
            for (_, s) in &c.sections {
                match s {
                    ParsedSection::Voxels(v) => voxels += v.len(),
                    ParsedSection::Whole(_) | ParsedSection::Uniform(_) => whole += 1,
                }
            }
        }
    }
    // the frames were chosen to hold disks (post-process marks), springs (fluid ticks) and big ore veins (whole sections)
    assert!(
        voxels > 500 && whole > 5 && ticks >= 4 && marks > 100,
        "{voxels} {whole} {ticks} {marks}"
    );
}

#[test]
fn the_fixture_frames_are_declined_in_strict_mode_because_trees_and_vegetation_are_missing() {
    let env = env();
    let mut kernel = Kernel::new(&env);
    for name in FRAMES {
        let frame = std::fs::read(format!("{WP4}/frame-{name}.fsn1")).unwrap();
        assert!(kernel.run(&frame, Mode::Strict, false).is_err(), "{name}");
    }
}
