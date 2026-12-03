use gaius_worldgen::features::jdkhash::JdkHashSet;
use gaius_worldgen::features::pos::BlockPos;

fn parse_position(text: &str) -> BlockPos {
    let mut parts = text.split(',').map(|part| part.parse::<i32>().unwrap());
    let position = BlockPos::new(parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
    assert!(parts.next().is_none());
    position
}

fn snapshot(set: &JdkHashSet<BlockPos>) -> Vec<BlockPos> {
    set.iter().copied().collect()
}

#[test]
fn jdk_hashset_sequence_matches_vanilla_fixture() {
    let Ok(path) = std::env::var("GAIUS_FEATURES_FIXTURES") else {
        eprintln!("skipping JVM fixture test: GAIUS_FEATURES_FIXTURES is unset");
        return;
    };
    let fixture = std::fs::read_to_string(std::path::Path::new(&path).join("jdkhash-sequence.tsv"))
        .expect("read JDK HashSet fixture");
    let mut set = JdkHashSet::new();
    let mut compared = 0usize;

    for (line_index, line) in fixture.lines().enumerate() {
        let fields: Vec<_> = line.split('\t').collect();
        let action = fields[0];
        match action {
            "A" | "R" => {
                assert_eq!(fields.len(), 5, "fixture line {}", line_index + 1);
                let position = BlockPos::new(
                    fields[1].parse().unwrap(),
                    fields[2].parse().unwrap(),
                    fields[3].parse().unwrap(),
                );
                if action == "A" {
                    set.insert(position);
                } else {
                    set.remove(&position);
                }
                let expected = if fields[4].is_empty() {
                    Vec::new()
                } else {
                    fields[4].split(';').map(parse_position).collect()
                };
                assert_eq!(
                    snapshot(&set),
                    expected,
                    "JDK order after {} at fixture line {}",
                    action,
                    line_index + 1
                );
            }
            "I" => {
                assert_eq!(fields.len(), 4, "fixture line {}", line_index + 1);
                let period: usize = fields[1].parse().unwrap();
                let remainder: usize = fields[2].parse().unwrap();
                let order = snapshot(&set);
                for (index, position) in order.into_iter().enumerate() {
                    if index % period == remainder {
                        set.iterator_remove(&position);
                    }
                }
                let expected = if fields[3].is_empty() {
                    Vec::new()
                } else {
                    fields[3].split(';').map(parse_position).collect()
                };
                assert_eq!(
                    snapshot(&set),
                    expected,
                    "JDK iterator.remove order at fixture line {}",
                    line_index + 1
                );
            }
            other => panic!("unknown fixture operation {other:?} at line {}", line_index + 1),
        }
        compared += 1;
    }
    assert!(compared > 50, "fixture should exercise individual operations");
}
