#[test]
fn structure_reference_regression_fixture_matches_oracle_chunk() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/26.3/features/wp5/structure-references-82014219.txt");
    let fixture = std::fs::read_to_string(&path).unwrap();
    let value = |key: &str| {
        fixture
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")))
            .unwrap_or_else(|| panic!("missing {key} in {}", path.display()))
    };
    assert_eq!(value("seed"), "82014219");
    assert_eq!(value("region"), "2542,-2485,8,8");
    assert_eq!(value("chunk"), "2544,-2480");
    assert_eq!(value("minecraft:ruined_portal_ocean"), "-10651518891536");
    assert_eq!(value("minecraft:mineshaft"), "-10655813858836");
    assert_eq!(
        value("expected_keys"),
        "minecraft:ruined_portal_ocean,minecraft:mineshaft"
    );
    assert_eq!(value("baseline_keys"), value("expected_keys"));
}
