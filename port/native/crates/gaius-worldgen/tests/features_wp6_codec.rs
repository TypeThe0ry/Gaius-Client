//! Exact GVAL configurations rejected by the real vanilla codec; regenerate the JVM evidence with
//! `golden/features/wp6/run-synth.sh <out> --codec-rejections`.
use gaius_worldgen::features::exec::{feature::FeatureSlot, ExecEnv, ExecError};
use gaius_worldgen::features::{ir::FeatureIr, value::Value};

fn rejects(bytes: &[u8]) {
    let image = include_bytes!("../../../fixtures/26.3/features/wp3/gfir-26.3.bin");
    gaius_worldgen::features::ir::assert_canonical_26_3_gfir(image, "WP6 codec fixture");
    let env = ExecEnv::new(FeatureIr::decode_complete(image).unwrap()).unwrap();
    let value = Value::decode_gval(bytes).unwrap();
    assert!(
        matches!(
            FeatureSlot::compile(&env, &value),
            FeatureSlot::Broken(ExecError::Config(_))
        ),
        "vanilla codec rejection must be a compile-time config error"
    );
}

#[test]
fn vanilla_codec_rejects_root_r3_case_2360_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-root-r3-2360.gval"
    ));
}

#[test]
fn vanilla_codec_rejects_root_r4_case_2186_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-root-r4-2186.gval"
    ));
}

#[test]
fn vanilla_codec_rejects_root_r5_case_2492_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-root-r5-2492.gval"
    ));
}

#[test]
fn vanilla_codec_rejects_root_r1_case_74_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-root-r1-74.gval"
    ));
}

#[test]
fn vanilla_codec_rejects_root_r1_case_188_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-root-r1-188.gval"
    ));
}

#[test]
fn vanilla_codec_rejects_root_r2_case_56_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-root-r2-56.gval"
    ));
}

#[test]
fn vanilla_codec_rejects_block_column_all_zero_weights_at_compile_time() {
    rejects(include_bytes!(
        "../../../fixtures/26.3/features/wp6/codec-column-zero-weights.gval"
    ));
}
