use gaius_worldgen::features::dir::{Axis, AxisDirection, Direction, Plane};
use gaius_worldgen::features::random::{BitRandom, LegacyRandomSource};
use gaius_worldgen::features::util;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Down => "DOWN",
        Direction::Up => "UP",
        Direction::North => "NORTH",
        Direction::South => "SOUTH",
        Direction::West => "WEST",
        Direction::East => "EAST",
    }
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "X",
        Axis::Y => "Y",
        Axis::Z => "Z",
    }
}

fn plane_name(plane: Plane) -> &'static str {
    match plane {
        Plane::Horizontal => "HORIZONTAL",
        Plane::Vertical => "VERTICAL",
    }
}

fn parse_direction(name: &str) -> Direction {
    match name {
        "DOWN" => Direction::Down,
        "UP" => Direction::Up,
        "NORTH" => Direction::North,
        "SOUTH" => Direction::South,
        "WEST" => Direction::West,
        "EAST" => Direction::East,
        other => panic!("unknown direction {other:?}"),
    }
}

fn parse_plane(name: &str) -> Plane {
    match name {
        "HORIZONTAL" => Plane::Horizontal,
        "VERTICAL" => Plane::Vertical,
        other => panic!("unknown plane {other:?}"),
    }
}

fn parse_ints(text: &str) -> Vec<i32> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split(',').map(|part| part.parse().unwrap()).collect()
    }
}

fn direction_list(directions: &[Direction]) -> String {
    directions
        .iter()
        .map(|direction| direction_name(*direction))
        .collect::<Vec<_>>()
        .join(",")
}

fn run_action(fields: &[&str], line: usize) {
    let action = fields[0];
    let seed: i64 = fields[1].parse().unwrap();
    let input = fields[2];
    let expected = fields[3];
    let expected_post: i32 = fields[4].parse().unwrap();
    let mut random = LegacyRandomSource::new(seed);

    match action {
        "SHUFFLE" | "COPY" => {
            let length: usize = input.parse().unwrap();
            let mut values: Vec<i32> = (0..length as i32).collect();
            if action == "SHUFFLE" {
                util::shuffle(&mut values, &mut random);
            } else {
                values = util::shuffled_copy(&values, &mut random);
            }
            let expected_values = parse_ints(expected);
            assert_eq!(values, expected_values, "{action} output at fixture line {line}");
        }
        "PICK" => {
            let length: usize = input.parse().unwrap();
            let values: Vec<i32> = (0..length as i32).collect();
            let actual = *util::get_random(&values, &mut random).expect("fixture pick is nonempty");
            assert_eq!(actual.to_string(), expected, "PICK output at fixture line {line}");
        }
        "DIR_PICK" => {
            let actual = direction_name(Direction::get_random(&mut random));
            assert_eq!(actual, expected, "DIR_PICK output at fixture line {line}");
        }
        "DIR_SHUFFLE" => {
            let actual = direction_list(&Direction::all_shuffled(&mut random));
            assert_eq!(actual, expected, "DIR_SHUFFLE output at fixture line {line}");
        }
        "PLANE_PICK" => {
            let actual = direction_name(parse_plane(input).get_random_direction(&mut random));
            assert_eq!(actual, expected, "PLANE_PICK output at fixture line {line}");
        }
        "PLANE_AXIS" => {
            let actual = axis_name(parse_plane(input).get_random_axis(&mut random));
            assert_eq!(actual, expected, "PLANE_AXIS output at fixture line {line}");
        }
        "PLANE_SHUFFLE" => {
            let plane = parse_plane(input);
            let actual = direction_list(&plane.shuffled_copy(&mut random));
            assert_eq!(actual, expected, "PLANE_SHUFFLE output at fixture line {line}");
        }
        other => panic!("unknown action {other:?} at fixture line {line}"),
    }

    assert_eq!(
        random.next_int(),
        expected_post,
        "post-operation RNG state at fixture line {line}"
    );
}

#[test]
fn shuffle_and_direction_match_vanilla_fixture() {
    let Some(path) = std::env::var_os("GAIUS_FEATURES_SHUFFLE_DIRECTION_FIXTURE").or_else(|| {
        std::env::var_os("GAIUS_FEATURES_FIXTURES")
            .map(|directory| PathBuf::from(directory).join("shuffle-direction.tsv").into_os_string())
    }) else {
        eprintln!("skipping shuffle/direction JVM fixture test: fixture env var is unset");
        return;
    };
    let fixture = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", PathBuf::from(path).display()));
    let mut actions = BTreeMap::<String, usize>::new();
    let mut shuffle_count = 0usize;
    let mut table_rows = 0usize;
    let mut index_rows = 0usize;

    for (line_index, line) in fixture.lines().enumerate() {
        let line_number = line_index + 1;
        let fields: Vec<_> = line.split('\t').collect();
        match fields[0] {
            "TABLE" => {
                assert_eq!(fields.len(), 3, "TABLE shape at line {line_number}");
                let actual = match fields[1] {
                    "DIRECTION" => Direction::values()
                        .iter()
                        .map(|value| direction_name(*value))
                        .collect::<Vec<_>>()
                        .join(","),
                    "AXIS" => Axis::values()
                        .iter()
                        .map(|value| axis_name(*value))
                        .collect::<Vec<_>>()
                        .join(","),
                    "PLANE" => [Plane::Horizontal, Plane::Vertical]
                        .iter()
                        .map(|value| plane_name(*value))
                        .collect::<Vec<_>>()
                        .join(","),
                    other => panic!("unknown TABLE kind {other:?} at line {line_number}"),
                };
                assert_eq!(actual, fields[2], "enum table at line {line_number}");
                table_rows += 1;
            }
            "DIR_TABLE" => {
                assert_eq!(fields.len(), 6, "DIR_TABLE shape at line {line_number}");
                let direction = parse_direction(fields[1]);
                let step = direction.step();
                assert_eq!(
                    format!("{},{},{}", step.x, step.y, step.z),
                    fields[2],
                    "direction step at line {line_number}"
                );
                assert_eq!(
                    axis_name(direction.axis()),
                    fields[3],
                    "direction axis at line {line_number}"
                );
                let axis_direction = match direction.axis_direction() {
                    AxisDirection::Positive => "POSITIVE",
                    AxisDirection::Negative => "NEGATIVE",
                };
                assert_eq!(axis_direction, fields[4], "axis direction at line {line_number}");
                assert_eq!(
                    direction_name(direction.opposite()),
                    fields[5],
                    "opposite at line {line_number}"
                );
                table_rows += 1;
            }
            "PLANE_TABLE" => {
                assert_eq!(fields.len(), 4, "PLANE_TABLE shape at line {line_number}");
                let plane = parse_plane(fields[1]);
                let actual_directions = direction_list(plane.directions());
                let actual_axes = plane
                    .axes()
                    .iter()
                    .map(|axis| axis_name(*axis))
                    .collect::<Vec<_>>()
                    .join(",");
                assert_eq!(actual_directions, fields[2], "plane directions at line {line_number}");
                assert_eq!(actual_axes, fields[3], "plane axes at line {line_number}");
                for direction in Direction::values() {
                    assert_eq!(
                        plane.test(*direction),
                        fields[2].split(',').any(|name| name == direction_name(*direction)),
                        "plane membership at line {line_number}"
                    );
                }
                table_rows += 1;
            }
            "INDEX3" | "INDEX2" => {
                assert_eq!(fields.len(), 3, "index row shape at line {line_number}");
                let value: i32 = fields[1].parse().unwrap();
                let actual = if fields[0] == "INDEX3" {
                    Direction::from_3d_data_value(value)
                } else {
                    Direction::from_2d_data_value(value)
                };
                assert_eq!(
                    direction_name(actual),
                    fields[2],
                    "direction index at line {line_number}"
                );
                index_rows += 1;
            }
            action => {
                assert_eq!(fields.len(), 5, "action row shape at line {line_number}");
                run_action(&fields, line_number);
                *actions.entry(action.to_owned()).or_default() += 1;
                if action == "SHUFFLE" {
                    shuffle_count += 1;
                }
            }
        }
    }

    assert_eq!(table_rows, 11, "all enum, direction, and plane tables are present");
    assert_eq!(index_rows, 402, "all 2D and 3D index rows are present");
    for action in [
        "COPY",
        "PICK",
        "DIR_PICK",
        "DIR_SHUFFLE",
        "PLANE_PICK",
        "PLANE_AXIS",
        "PLANE_SHUFFLE",
    ] {
        assert!(
            actions.get(action).copied().unwrap_or(0) > 0,
            "fixture lacks {action} rows"
        );
    }
    if std::env::var_os("GAIUS_FEATURES_EXPECT_BIG").is_some() {
        assert!(
            shuffle_count >= 100_000,
            "big fixture needs >=100,000 shuffles, got {shuffle_count}"
        );
    }
    eprintln!(
        "shuffle_direction_rows={} shuffle_cases={} index_cases={} actions={actions:?}",
        fixture.lines().count(),
        shuffle_count,
        index_rows
    );
}
