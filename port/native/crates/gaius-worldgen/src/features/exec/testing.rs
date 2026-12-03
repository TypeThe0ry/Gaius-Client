//! Test support: the committed GFIR fixture as an execution environment and synthetic worlds over it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::env::{ExecEnv, StateId};
use super::world::SnapshotWorld;
use super::Res;
use crate::features::ir::FeatureIr;
use crate::features::pos::BlockPos;

pub fn fixture_dir() -> PathBuf {
    match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
        Some(dir) => PathBuf::from(dir).join("wp3"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp3"),
    }
}

fn canonical_gfir_path() -> PathBuf {
    std::env::var_os("GAIUS_FEATURES_GFIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| fixture_dir().join("gfir-26.3.bin"))
}

fn load_canonical_gfir(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    crate::features::ir::assert_canonical_26_3_gfir(&bytes, &path.display().to_string());
    bytes
}

/// The single canonical-image loader used by all feature-test environments.
pub fn canonical_gfir_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| load_canonical_gfir(&canonical_gfir_path()))
}

/// The environment of the committed real GFIR image (built once per test process).
pub fn env() -> &'static ExecEnv {
    static ENV: OnceLock<ExecEnv> = OnceLock::new();
    ENV.get_or_init(|| {
        ExecEnv::new(FeatureIr::decode_complete(canonical_gfir_bytes()).expect("decode gfir")).expect("env")
    })
}

#[test]
fn canonical_gfir_loader_rejects_modified_26_3_image() {
    const CHILD: &str = "GAIUS_CANONICAL_GFIR_GUARD_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let _ = crate::features::exec::veg::common::test_support::env();
        panic!("stale GFIR unexpectedly passed the canonical guard");
    }

    let stale = std::env::temp_dir().join(format!(
        "gaius-stale-gfir-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let stale_bytes = if let Some(path) = std::env::var_os("GAIUS_TEST_STALE_GFIR") {
        std::fs::read(path).expect("read stale GFIR fixture")
    } else {
        let mut bytes = std::fs::read(fixture_dir().join("gfir-26.3.bin")).expect("read canonical test fixture");
        bytes[0] ^= 1;
        bytes
    };
    std::fs::write(&stale, stale_bytes).expect("write stale test image");
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .arg("canonical_gfir_loader_rejects_modified_26_3_image")
        .arg("--nocapture")
        .env(CHILD, "1")
        .env("GAIUS_FEATURES_GFIR", &stale)
        .output()
        .expect("run stale-image guard child");
    std::fs::remove_file(&stale).expect("remove stale test image");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "stale GFIR was accepted: {text}");
    assert!(text.contains("non-canonical 26.3 GFIR loaded by"), "{text}");
    assert!(
        !text.contains("decode gfir"),
        "stale image failed after the guard: {text}"
    );
}

/// The first state of a block by name (the only one for property-less blocks; the lowest property ordinals else).
pub fn state_of(env: &ExecEnv, name: &str) -> StateId {
    let bi = env.block_index(name).unwrap_or_else(|e| panic!("{e}"));
    env.states
        .iter()
        .position(|s| s.block == bi)
        .unwrap_or_else(|| panic!("block {name} has no state")) as StateId
}

/// A world centred on chunk (0, 0): air above `surface` (exclusive), `ground` up to and including it, with the six
/// heightmaps set from that column profile (first available y = surface + 1).
pub fn flat_world(env: &ExecEnv, ground: &str, surface: i32) -> SnapshotWorld {
    let mut w = SnapshotWorld::filled(env, (0, 0), (-64, 384, 63), env.air, 0, 12345).expect("world");
    let id = state_of(env, ground);
    for x in -16..32 {
        for z in -16..32 {
            for y in -64..=surface {
                w.set_state(BlockPos::new(x, y, z), id).expect("set");
            }
        }
    }
    for chunk in 0..9 {
        for kind in 0..6u8 {
            w.set_heightmap(chunk, kind, vec![surface + 1; 256]).expect("map");
        }
    }
    w
}

pub fn ok<T>(r: Res<T>) -> T {
    r.unwrap_or_else(|e| panic!("unexpected exec error: {e}"))
}
