//! Test support of the tree module using the canonical 26.3 GFIR image.

use std::sync::OnceLock;

use crate::features::exec::env::ExecEnv;
use crate::features::ir::FeatureIr;

/// The environment of the WP5 image (built once per test process).
pub fn env5() -> &'static ExecEnv {
    static ENV: OnceLock<ExecEnv> = OnceLock::new();
    ENV.get_or_init(|| {
        ExecEnv::new(
            FeatureIr::decode_complete(crate::features::exec::testing::canonical_gfir_bytes()).expect("decode gfir"),
        )
        .expect("env")
    })
}
