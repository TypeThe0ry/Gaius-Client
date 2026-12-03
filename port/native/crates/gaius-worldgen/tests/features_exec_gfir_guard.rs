use std::process::Command;

#[test]
fn cli_rejects_unregistered_valid_gfir_before_decoding() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/26.3/features/wp5/gfir-26.3-stale-wp5.bin"
    );
    let path = std::env::var_os("GAIUS_TEST_STALE_GFIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| fixture.into());
    let image = std::fs::read(path).expect("read stale GFIR fixture");
    assert!(gaius_worldgen::features::ir::FeatureIr::decode_complete(&image).is_ok());

    let stale = std::env::temp_dir().join(format!(
        "gaius-cli-unregistered-gfir-{}-{}.bin",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::write(&stale, image).expect("write test GFIR");
    let output = Command::new(env!("CARGO_BIN_EXE_gaius-features-exec"))
        .args(["--profile", "26.3", "--gfir"])
        .arg(&stale)
        .arg("--print-skip")
        .output()
        .expect("run features CLI");
    std::fs::remove_file(&stale).expect("remove test GFIR");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "unregistered GFIR was accepted");
    assert!(stderr.contains("non-canonical 26.3 GFIR"), "{stderr}");
    assert!(!stderr.contains("decode image"), "{stderr}");
}
