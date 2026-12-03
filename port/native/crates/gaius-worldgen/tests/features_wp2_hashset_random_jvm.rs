use std::fs::File;
use std::io::{BufReader, ErrorKind, Read};
use std::path::Path;

use gaius_worldgen::features::jdkhash::{union_order, JdkHashSet};
use gaius_worldgen::features::pos::BlockPos;

const RESET_A: u8 = 0;
const ADD_A: u8 = 1;
const REMOVE_A: u8 = 2;
const ITER_A: u8 = 3;
const RESET_B: u8 = 4;
const ADD_B: u8 = 5;
const REMOVE_B: u8 = 6;
const ITER_B: u8 = 7;
const CHECK_UNION: u8 = 8;
const BEGIN_STRUCT: u8 = 9;
const END_STRUCT: u8 = 10;

fn read_u32(reader: &mut impl Read) -> u32 {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes).expect("read oracle u32");
    u32::from_be_bytes(bytes)
}

fn read_u64(reader: &mut impl Read) -> u64 {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes).expect("read oracle u64");
    u64::from_be_bytes(bytes)
}

fn check_order(
    label: &str,
    positions: impl IntoIterator<Item = BlockPos>,
    expected_count: u32,
    reader: &mut impl Read,
) {
    let actual: Vec<BlockPos> = positions.into_iter().collect();
    assert_eq!(
        actual.len() as u32,
        expected_count,
        "JVM iteration count mismatch after {label}"
    );
    for (index, actual) in actual.into_iter().enumerate() {
        let expected = BlockPos::new(
            read_u32(reader) as i32,
            read_u32(reader) as i32,
            read_u32(reader) as i32,
        );
        assert_eq!(
            actual, expected,
            "JVM iteration order mismatch after {label} at index {index}"
        );
    }
}

#[test]
fn million_reproducible_hashset_sequences_match_jvm_order_exactly() {
    let Ok(fixture_dir) = std::env::var("GAIUS_FEATURES_FIXTURES") else {
        eprintln!("skipping JVM random fixture test: GAIUS_FEATURES_FIXTURES is unset");
        return;
    };
    let path = Path::new(&fixture_dir).join("jdkhash-random-v3.bin");
    if !path.is_file() {
        assert!(
            std::env::var_os("GAIUS_HASHSET_ACCEPTANCE").is_none(),
            "acceptance run requires the generated JVM oracle at {}",
            path.display()
        );
        eprintln!(
            "skipping JVM random fixture test: generated oracle is absent at {}",
            path.display()
        );
        return;
    }
    let mut reader = BufReader::new(File::open(&path).expect("open compact JVM oracle"));
    let mut magic = [0; 8];
    reader.read_exact(&mut magic).expect("read oracle header");
    assert_eq!(&magic, b"JHWPRNG3", "fixture format");
    assert_eq!(read_u32(&mut reader), 3, "fixture version");
    let random_sequences = read_u32(&mut reader);
    let tree_sequences = read_u32(&mut reader);
    let maximum_size = read_u32(&mut reader);
    let seed = read_u64(&mut reader);
    assert_eq!(maximum_size, 5_000);
    assert_eq!(seed, 0x51f15e5d0badcafe);
    let fixture_len = std::fs::metadata(&path).expect("stat compact oracle").len();
    assert!(fixture_len >= 48, "truncated oracle");

    let mut first = JdkHashSet::new();
    let mut second = JdkHashSet::new();
    let mut total_tree_bins = 0u64;
    let mut total_resizes = 0u64;
    let mut total_splits = 0u64;
    let mut tie_break_hit = false;
    let mut compared = 0u64;
    let mut iterator_scans_with_tree_bins = 0u64;
    let mut structural_sequence_open = false;
    let mut structural_sequences_checked = 0u64;
    let mut structural_sequences_with_four_resizes = 0u64;
    let mut minimum_structural_resizes = u64::MAX;
    let mut maximum_observed_size = 0usize;
    let mut footer_record_count = None;

    loop {
        let mut opcode = [0];
        match reader.read_exact(&mut opcode) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => break,
            Err(error) => panic!("read oracle opcode: {error}"),
        }
        if opcode[0] == b'E' {
            let mut footer_tail = [0; 7];
            reader.read_exact(&mut footer_tail).expect("read oracle footer");
            assert_eq!(&footer_tail, b"NDJHW01", "oracle footer");
            footer_record_count = Some(read_u64(&mut reader));
            let mut trailing = [0; 1];
            assert_eq!(
                reader.read(&mut trailing).expect("check oracle end"),
                0,
                "trailing oracle bytes"
            );
            break;
        }
        let opcode = opcode[0];
        let x = read_u32(&mut reader) as i32;
        let y = read_u32(&mut reader) as i32;
        let z = read_u32(&mut reader) as i32;
        let expected_count = read_u32(&mut reader);
        let position = BlockPos::new(x, y, z);
        let mut target_is_first = true;

        match opcode {
            RESET_A => {
                let counters = first.counters();
                total_tree_bins += counters.tree_bins;
                total_resizes += counters.resizes;
                total_splits += counters.splits;
                tie_break_hit |= counters.tie_break_hit;
                first = JdkHashSet::new();
            }
            ADD_A => {
                first.insert(position);
            }
            REMOVE_A => {
                first.remove(&position);
            }
            ITER_A => {
                let period = (x as usize).max(1);
                let remainder = y as usize;
                if first.counters().tree_bins > 0 {
                    iterator_scans_with_tree_bins += 1;
                }
                let before = first.iter().copied().collect::<Vec<_>>();
                for (index, key) in before.into_iter().enumerate() {
                    if index % period == remainder {
                        first.iterator_remove(&key);
                    }
                }
            }
            RESET_B => {
                let counters = second.counters();
                total_tree_bins += counters.tree_bins;
                total_resizes += counters.resizes;
                total_splits += counters.splits;
                tie_break_hit |= counters.tie_break_hit;
                second = JdkHashSet::new();
                target_is_first = false;
            }
            ADD_B => {
                second.insert(position);
                target_is_first = false;
            }
            REMOVE_B => {
                second.remove(&position);
                target_is_first = false;
            }
            ITER_B => {
                let period = (x as usize).max(1);
                let remainder = y as usize;
                let before = second.iter().copied().collect::<Vec<_>>();
                for (index, key) in before.into_iter().enumerate() {
                    if index % period == remainder {
                        second.iterator_remove(&key);
                    }
                }
                target_is_first = false;
            }
            CHECK_UNION => {
                let union = union_order(&first, &second);
                check_order("Sets.union", union, expected_count, &mut reader);
                compared += 1;
                continue;
            }
            BEGIN_STRUCT => {
                assert!(!structural_sequence_open, "nested structural sequence");
                assert!(
                    first.is_empty() && second.is_empty(),
                    "structural start requires fresh sets"
                );
                structural_sequence_open = true;
            }
            END_STRUCT => {
                assert!(structural_sequence_open, "structural end without start");
                let resizes = first.counters().resizes + second.counters().resizes;
                minimum_structural_resizes = minimum_structural_resizes.min(resizes);
                structural_sequences_checked += 1;
                if resizes >= 4 {
                    structural_sequences_with_four_resizes += 1;
                }
                assert!(
                    resizes >= 4,
                    "structural sequence had fewer than four resizes: {resizes}"
                );
                structural_sequence_open = false;
            }
            other => panic!("unknown oracle opcode {other}"),
        }
        maximum_observed_size = maximum_observed_size.max(first.len()).max(second.len());
        if target_is_first {
            check_order("set operation", first.iter().copied(), expected_count, &mut reader);
        } else {
            check_order("set operation", second.iter().copied(), expected_count, &mut reader);
        }
        compared += 1;
    }

    assert_eq!(
        maximum_observed_size, maximum_size as usize,
        "size sweep did not reach maximum size"
    );
    assert!(compared >= random_sequences as u64 + tree_sequences as u64);
    assert!(!structural_sequence_open, "unterminated structural sequence");
    assert_eq!(structural_sequences_checked, tree_sequences as u64);
    assert_eq!(structural_sequences_with_four_resizes, tree_sequences as u64);
    assert_eq!(
        footer_record_count,
        Some(compared),
        "oracle record count / truncation check"
    );
    for counters in [first.counters(), second.counters()] {
        total_tree_bins += counters.tree_bins;
        total_resizes += counters.resizes;
        total_splits += counters.splits;
        tie_break_hit |= counters.tie_break_hit;
    }
    assert!(
        !tie_break_hit,
        "oracle run must not use nondeterministic identity tie breaks"
    );
    if tree_sequences > 0 {
        assert!(
            total_tree_bins >= tree_sequences as u64,
            "treeification coverage: {total_tree_bins}"
        );
        assert!(
            total_resizes >= (tree_sequences as u64) * 3,
            "resize coverage: {total_resizes}"
        );
        assert!(
            total_splits >= tree_sequences as u64,
            "tree split/untreeify coverage: {total_splits}"
        );
        assert!(
            iterator_scans_with_tree_bins >= tree_sequences as u64,
            "tree-bin iterator.remove coverage: {iterator_scans_with_tree_bins}/{tree_sequences}"
        );
    }
    if std::env::var_os("GAIUS_HASHSET_ACCEPTANCE").is_some() {
        assert_eq!(random_sequences, 1_000_000, "acceptance random sequence count");
        assert!(tree_sequences >= 100_000, "acceptance structural sequence count");
        assert!(total_tree_bins >= 20_000);
        assert!(total_splits >= 10_000);
        assert!(iterator_scans_with_tree_bins >= 10_000);
        assert!(structural_sequences_with_four_resizes >= 100_000);
    }
    eprintln!(
        "JVM exact-order oracle verified: random_sequences={random_sequences} structural_sequences={structural_sequences_checked} \
         sequences_with_4plus_resizes={structural_sequences_with_four_resizes} min_structural_resizes={minimum_structural_resizes} \
         checkpoints={compared} max_size={maximum_observed_size} tree_bins={total_tree_bins} \
         resizes={total_resizes} splits={total_splits} tree_bin_iterator_scans={iterator_scans_with_tree_bins}"
    );
}
