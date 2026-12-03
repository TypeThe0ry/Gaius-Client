//! Differential tests of the baked FEATURES image against a fresh vanilla fixture.
//!
//! Inputs, first match wins:
//! 1. `GAIUS_FEATURES_IMAGE` + `GAIUS_FEATURES_FIXTURE`: an explicit image and its fixture text (mutation runs);
//! 2. `GAIUS_FEATURES_FIXTURES=<dir>`: the big variant, a directory holding `features-ir-26.3.bin` and the full
//!    `features-ir-26.3.bin.fixture.txt` written by the JVM harness (all 35,723 state rows, all tags);
//! 3. the committed subset in `port/native/fixtures/26.3/features` (image, 1000 state rows, all other facts).
//!
//! Each test is named for the fault class it detects; `port/scripts/features-kernel/mutation-matrix.sh` runs the
//! named test of every `ir-*` mutation against a mutated bake and expects exactly that test to fail.

use std::path::PathBuf;

use gaius_worldgen::features::ir::{DecodedFeatureIr, FeatureIr};
use gaius_worldgen::features::verify::{self, Fixture};

struct Inputs {
    bytes: Vec<u8>,
    image: DecodedFeatureIr,
    fixture: Fixture,
}

fn committed_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features")
}

fn inputs() -> Inputs {
    let use_committed_image =
        std::env::var_os("GAIUS_FEATURES_IMAGE").is_none() && std::env::var_os("GAIUS_FEATURES_FIXTURES").is_none();
    let (image_path, fixture_path) = match (
        std::env::var_os("GAIUS_FEATURES_IMAGE"),
        std::env::var_os("GAIUS_FEATURES_FIXTURE"),
        std::env::var_os("GAIUS_FEATURES_FIXTURES"),
    ) {
        (Some(image), Some(fixture), _) => (PathBuf::from(image), PathBuf::from(fixture)),
        (_, _, Some(dir)) => {
            let dir = PathBuf::from(dir);
            (
                dir.join("features-ir-26.3.bin"),
                dir.join("features-ir-26.3.bin.fixture.txt"),
            )
        }
        _ => {
            let dir = committed_dir();
            (dir.join("features-ir-26.3.bin"), dir.join("fixture.txt"))
        }
    };
    let bytes = std::fs::read(&image_path).unwrap_or_else(|error| panic!("cannot read image {image_path:?}: {error}"));
    if use_committed_image {
        gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&bytes, "committed differential fixture");
    }
    let text = std::fs::read_to_string(&fixture_path)
        .unwrap_or_else(|error| panic!("cannot read fixture {fixture_path:?}: {error}"));
    let image = FeatureIr::decode_complete(&bytes).unwrap_or_else(|error| panic!("image does not decode: {error}"));
    let fixture = Fixture::parse(&text).unwrap_or_else(|error| panic!("{error}"));
    Inputs { bytes, image, fixture }
}

fn expect_no_diffs(name: &str, diffs: Vec<String>) {
    assert!(
        diffs.is_empty(),
        "{name}: {} difference(s):\n{}",
        diffs.len(),
        diffs.join("\n")
    );
}

#[test]
fn image_identity_matches_fixture() {
    let inputs = inputs();
    expect_no_diffs(
        "image identity",
        verify::check_image_identity(&inputs.bytes, &inputs.fixture),
    );
}

#[test]
fn image_round_trips_byte_identically() {
    let inputs = inputs();
    assert_eq!(inputs.image.image.encode().unwrap(), inputs.bytes);
}

#[test]
fn block_table_matches_vanilla() {
    let inputs = inputs();
    expect_no_diffs("block table", verify::check_blocks(&inputs.image, &inputs.fixture));
}

#[test]
fn block_states_match_vanilla() {
    let inputs = inputs();
    assert!(!inputs.fixture.states.is_empty(), "fixture has no state rows");
    expect_no_diffs("block states", verify::check_states(&inputs.image, &inputs.fixture));
}

#[test]
fn set_value_and_state_lookup_match_vanilla() {
    let inputs = inputs();
    assert!(inputs.fixture.set_value_all.is_some(), "fixture has no SVALL row");
    expect_no_diffs("set_value", verify::check_set_value(&inputs.image, &inputs.fixture));
}

#[test]
fn tag_membership_matches_vanilla() {
    let inputs = inputs();
    assert!(!inputs.fixture.tags.is_empty(), "fixture has no tag rows");
    expect_no_diffs("tags", verify::check_tags(&inputs.image, &inputs.fixture));
}

#[test]
fn feature_sequence_matches_vanilla() {
    let inputs = inputs();
    assert!(!inputs.fixture.sequence.is_empty(), "fixture has no sequence rows");
    expect_no_diffs("sequence", verify::check_sequence(&inputs.image, &inputs.fixture));
}

#[test]
fn biome_data_and_has_feature_match_vanilla() {
    let inputs = inputs();
    assert!(!inputs.fixture.biomes.is_empty(), "fixture has no biome rows");
    expect_no_diffs("biomes", verify::check_biomes(&inputs.image, &inputs.fixture));
}

#[test]
fn program_trees_match_fresh_vanilla_encoding() {
    let inputs = inputs();
    assert!(!inputs.fixture.programs.is_empty(), "fixture has no program rows");
    expect_no_diffs("programs", verify::check_programs(&inputs.image, &inputs.fixture));
}

#[test]
fn closure_types_are_members_of_their_vanilla_registries() {
    let inputs = inputs();
    assert!(!inputs.fixture.registries.is_empty(), "fixture has no registry rows");
    expect_no_diffs("closure types", verify::check_types(&inputs.image, &inputs.fixture));
}

#[test]
fn block_class_behaviour_matches_reflection() {
    let inputs = inputs();
    assert!(!inputs.fixture.behaviour.is_empty(), "fixture has no BC rows");
    expect_no_diffs("behaviour", verify::check_behaviour(&inputs.image, &inputs.fixture));
}

// ---------------------------------------------------------------------------------------------------------
// Strict schema validation of the real image (B1): zero unsupported nodes, unknown fields rejected for every
// type of the closure, required fields enforced, the typed loader dispatches on the record kind.

use gaius_worldgen::features::coverage::TypeKind;
use gaius_worldgen::features::program::schema::{lookup, validate_program};
use gaius_worldgen::features::program::{ProgramKind, TypedProgram};
use gaius_worldgen::features::value::Value;

#[derive(Clone, Copy)]
enum Step {
    Field(usize),
    Item(usize),
}

/// Finds every typed node (`type` or `predicate_type` discriminator), skipping block state property maps.
fn typed_nodes(value: &Value, path: &mut Vec<Step>, out: &mut Vec<(Vec<Step>, String, bool)>) {
    match value {
        Value::Map(fields) => {
            for (key, child) in fields {
                if let Value::Str(name) = child {
                    if key == "type" || key == "predicate_type" {
                        out.push((path.clone(), name.clone(), key == "predicate_type"));
                    }
                }
            }
            for (index, (key, child)) in fields.iter().enumerate() {
                if key == "properties" {
                    continue;
                }
                path.push(Step::Field(index));
                typed_nodes(child, path, out);
                path.pop();
            }
        }
        Value::List(items) => {
            for (index, child) in items.iter().enumerate() {
                path.push(Step::Item(index));
                typed_nodes(child, path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

fn node_at<'a>(value: &'a mut Value, path: &[Step]) -> &'a mut Value {
    let mut current = value;
    for step in path {
        current = match (step, current) {
            (Step::Field(index), Value::Map(fields)) => &mut fields[*index].1,
            (Step::Item(index), Value::List(items)) => &mut items[*index],
            _ => panic!("path does not match the tree"),
        };
    }
    current
}

#[test]
fn schema_validates_the_real_image_with_zero_unsupported_nodes() {
    let inputs = inputs();
    let report = &inputs.image.validation;
    assert!(
        report.unsupported.is_empty(),
        "unsupported types: {:?}",
        report.unsupported
    );
    assert!(
        report.schema_less.is_empty(),
        "types without schema row: {:?}",
        report.schema_less
    );
    assert!(
        report.checked_nodes > 1000,
        "checked only {} typed nodes",
        report.checked_nodes
    );
    assert!(report.placed_roots >= inputs.image.programs.placed_count());
    // The strict typed loader accepts every record and dispatches on the record kind.
    let typed = inputs.image.programs.typed_programs().expect("strict typed decode");
    assert_eq!(typed.len(), inputs.image.programs.nodes.len());
    for (node, view) in inputs.image.programs.nodes.iter().zip(&typed) {
        match (node.kind, view) {
            (ProgramKind::Placed, TypedProgram::Placed(_)) | (ProgramKind::Configured, TypedProgram::Configured(_)) => {
            }
            _ => panic!("typed view does not match the record kind"),
        }
    }
}

#[test]
fn unknown_field_is_rejected_for_every_root_and_nested_type_of_the_closure() {
    let inputs = inputs();
    let mut seen_types = std::collections::BTreeSet::new();
    let mut injected = 0usize;
    let mut roots = std::collections::BTreeSet::new();
    for node in &inputs.image.programs.nodes {
        // root level: configured roots are feature nodes, placed roots are `{feature, placement}`
        let mut mutated = node.value.clone();
        if let Value::Map(fields) = &mut mutated {
            fields.push(("zz_unknown_field".to_owned(), Value::Bool(true)));
        }
        let failure =
            validate_program(node.kind, &mutated, true).expect_err("root with an unknown field must be rejected");
        assert!(failure.message.contains("unknown field"), "{failure}");
        if node.kind == ProgramKind::Configured {
            if let Value::Map(fields) = &node.value {
                if let Some((_, Value::Str(name))) = fields.iter().find(|(key, _)| key == "type") {
                    roots.insert(name.clone());
                }
            }
        }
        // nested typed nodes: the first occurrence of every discriminator name
        let mut nodes = Vec::new();
        typed_nodes(&node.value, &mut Vec::new(), &mut nodes);
        for (path, name, rule_test) in nodes {
            if !seen_types.insert((name.clone(), rule_test)) {
                continue;
            }
            let mut tree = node.value.clone();
            match node_at(&mut tree, &path) {
                Value::Map(fields) => fields.push(("zz_unknown_field".to_owned(), Value::Bool(true))),
                other => panic!("typed node is not a map: {other:?}"),
            }
            let failure = validate_program(node.kind, &tree, true)
                .expect_err(&format!("unknown field in `{name}` must be rejected"));
            assert!(failure.message.contains("unknown field"), "{name}: {failure}");
            injected += 1;
        }
    }
    assert!(
        roots.len() >= 29,
        "only {} configured root types were exercised",
        roots.len()
    );
    assert!(injected >= 100, "only {injected} nested node types were exercised");
}

#[test]
fn missing_required_field_is_rejected_for_every_type_with_a_required_field() {
    let inputs = inputs();
    let mut done = std::collections::BTreeSet::new();
    for node in &inputs.image.programs.nodes {
        let mut nodes = Vec::new();
        typed_nodes(&node.value, &mut Vec::new(), &mut nodes);
        for (path, name, rule_test) in nodes {
            let mut tree = node.value.clone();
            let Value::Map(fields) = node_at(&mut tree, &path) else {
                continue;
            };
            // pick the first required field of any kind's schema row that has this type name
            let row = [
                TypeKind::Feature,
                TypeKind::Placement,
                TypeKind::BlockPredicate,
                TypeKind::Provider,
                TypeKind::Placer,
                TypeKind::Decorator,
                TypeKind::Size,
                TypeKind::RuleTest,
            ]
            .into_iter()
            .filter_map(|kind| lookup(kind, &name))
            .find(|row| {
                row.3
                    .iter()
                    .any(|(field, required)| *required && fields.iter().any(|(key, _)| key == field))
            });
            let Some(row) = row else { continue };
            if !done.insert((name.clone(), rule_test)) {
                continue;
            }
            let (field, _) = row
                .3
                .iter()
                .find(|(field, required)| *required && fields.iter().any(|(key, _)| key == field))
                .unwrap();
            fields.retain(|(key, _)| key != field);
            let failure = validate_program(node.kind, &tree, true).expect_err(&format!("{name} without `{field}`"));
            assert!(failure.message.contains("missing required field"), "{name}: {failure}");
        }
    }
    assert!(done.len() >= 80, "only {} types were exercised", done.len());
}

#[test]
fn unknown_type_name_is_reported_as_unsupported_by_the_lenient_loader() {
    let inputs = inputs();
    let node = inputs
        .image
        .programs
        .nodes
        .iter()
        .find(|node| node.kind == ProgramKind::Configured)
        .unwrap();
    let mut tree = node.value.clone();
    if let Value::Map(fields) = &mut tree {
        for (key, value) in fields.iter_mut() {
            if key == "type" {
                *value = Value::Str("minecraft:bogus_feature".to_owned());
            }
        }
    }
    let lenient = validate_program(ProgramKind::Configured, &tree, true).unwrap();
    assert_eq!(lenient.unsupported.len(), 1);
    assert!(validate_program(ProgramKind::Configured, &tree, false).is_err());
}

// ---------------------------------------------------------------------------------------------------------
// Robustness on the real image: truncations, bit flips and word overwrites must never panic or abort. A flip
// without a refreshed checksum must always be rejected. `GAIUS_FEATURES_FUZZ` sets the iteration count
// (default 3,000; the acceptance run uses 100,000 with `--release`).

#[test]
fn real_image_mutations_and_truncations_fail_without_panicking() {
    use gaius_worldgen::features::ir::refresh_digest;
    let inputs = inputs();
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3_000);
    let threads = std::thread::available_parallelism()
        .map_or(2, |count| count.get())
        .clamp(1, 12);
    let bytes = &inputs.bytes;
    let accepted = std::sync::atomic::AtomicUsize::new(0);
    let rejected = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for worker in 0..threads {
            let accepted = &accepted;
            let rejected = &rejected;
            scope.spawn(move || {
                let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ ((worker as u64 + 1).wrapping_mul(0xbf58_476d_1ce4_e5b9));
                let mut next = move || {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state
                };
                let mut iteration = worker;
                while iteration < iterations {
                    let mut candidate = bytes.clone();
                    let refreshed = match next() % 4 {
                        0 => {
                            let end = (next() as usize) % candidate.len();
                            candidate.truncate(end);
                            false
                        }
                        1 => {
                            let index = (next() as usize) % candidate.len();
                            candidate[index] ^= 1 << (next() % 8);
                            false
                        }
                        2 => {
                            let index = (next() as usize) % candidate.len();
                            candidate[index] ^= 1 << (next() % 8);
                            refresh_digest(&mut candidate).is_ok()
                        }
                        _ => {
                            let index = (next() as usize) % (candidate.len() - 8);
                            let word = (next() as u32).to_le_bytes();
                            candidate[index..index + 4].copy_from_slice(&word);
                            refresh_digest(&mut candidate).is_ok()
                        }
                    };
                    let outcome = std::panic::catch_unwind(|| FeatureIr::decode_complete(&candidate));
                    let outcome = outcome.unwrap_or_else(|_| panic!("decoder panicked on mutation {iteration}"));
                    match outcome {
                        Ok(_) => {
                            assert!(
                                refreshed || candidate == *bytes,
                                "mutation {iteration} without a refreshed checksum was accepted"
                            );
                            accepted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        Err(_) => {
                            rejected.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    iteration += threads;
                }
            });
        }
    });
    let (accepted, rejected) = (
        accepted.load(std::sync::atomic::Ordering::Relaxed),
        rejected.load(std::sync::atomic::Ordering::Relaxed),
    );
    eprintln!("real image fuzz: iterations={iterations} threads={threads} rejected={rejected} accepted={accepted}");
    assert_eq!(accepted + rejected, iterations);
}

// ---------------------------------------------------------------------------------------------------------
// The Rust coverage verdict on the real closure (mirrors the Java matrix variants A/B/C and the behaviour rule).

use gaius_worldgen::features::coverage::{assess, CoverageInput, DimensionKind, GeneratorKind, TypeRef};

fn verdict(inputs: &Inputs, exec: &[TypeRef]) -> Vec<String> {
    let unbound: Vec<String> = inputs.image.tags.unbound_names().map(str::to_owned).collect();
    let input = CoverageInput {
        dimension: DimensionKind::Overworld,
        generator: GeneratorKind::NoiseBased,
        state_count: inputs.image.blocks.states.len(),
        reachable_types: &inputs.image.reachable_types,
        unbound_tags: &unbound,
        sequence_matches: true,
    };
    assess(&input, exec).reasons
}

#[test]
fn coverage_verdict_follows_the_exec_list_including_behaviour_classes() {
    let inputs = inputs();
    let all = inputs.image.reachable_types.clone();
    // variant B: exec list = every closure type -> the world is accepted
    assert!(verdict(&inputs, &all).is_empty());
    // variant A: empty exec list -> every closure type is named
    let declined = verdict(&inputs, &[]);
    assert_eq!(declined.len(), all.len());
    assert!(declined.iter().all(|reason| reason.starts_with("UNKNOWN_TYPE:")));
    // variant C: no ore -> exactly the ore feature type
    let without_ore: Vec<TypeRef> = all
        .iter()
        .filter(|entry| !(entry.kind == TypeKind::Feature && entry.name == "minecraft:ore"))
        .cloned()
        .collect();
    assert_eq!(verdict(&inputs, &without_ore), ["UNKNOWN_TYPE:feature:minecraft:ore"]);
    // a rule test type and a behaviour class are closure members like any other
    let behaviour = all
        .iter()
        .find(|entry| entry.kind == TypeKind::Behavior)
        .expect("the real closure has behaviour classes");
    let without_behaviour: Vec<TypeRef> = all.iter().filter(|entry| *entry != behaviour).cloned().collect();
    assert_eq!(
        verdict(&inputs, &without_behaviour),
        [format!("UNKNOWN_TYPE:behavior:{}", behaviour.name)]
    );
    assert!(all.iter().any(|entry| entry.kind == TypeKind::RuleTest));
    // every behaviour entry comes from a used class that overrides survival or shape updates
    for entry in all.iter().filter(|entry| entry.kind == TypeKind::Behavior) {
        let row = inputs.image.metadata.behavior_of(&entry.name).expect("behaviour row");
        assert!(row.closure_relevant(), "{}", entry.name);
    }
    // an image whose type name was replaced is named by the loader (variant iii)
    let mut bogus = inputs.image.programs.nodes.clone();
    for node in &mut bogus {
        if let Value::Map(fields) = &mut node.value {
            for (key, value) in fields.iter_mut() {
                if key == "type" && *value == Value::Str("minecraft:ore".into()) {
                    *value = Value::Str("minecraft:orb".into());
                }
            }
        }
    }
    let table = gaius_worldgen::features::program::ProgramTable { nodes: bogus };
    assert_eq!(table.decode_typed().unwrap(), ["feature:minecraft:orb"]);
}
