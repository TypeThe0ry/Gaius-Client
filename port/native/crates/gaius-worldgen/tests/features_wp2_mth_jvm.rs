use gaius_noise::mth::float as noise_float;
use gaius_worldgen::features::mth;
use gaius_worldgen::features::random::{BitRandom, LegacyRandomSource};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;

const STEP: u64 = 0x9e3779b97f4a7c15;
const SEED: u64 = 0x243f6a8885a308d3;
const DOUBLE_EDGES: [f64; 21] = [
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    0.0,
    -0.0,
    f64::from_bits(1),
    -f64::from_bits(1),
    f64::MIN_POSITIVE,
    -f64::MIN_POSITIVE,
    f64::MAX,
    -f64::MAX,
    1.0,
    -1.0,
    0.5,
    -0.5,
    2_147_483_648.0,
    -2_147_483_648.0,
    9_223_372_036_854_775_808.0,
    -9_223_372_036_854_775_808.0,
    std::f64::consts::PI,
    -std::f64::consts::PI,
];
const FLOAT_EDGES: [f32; 17] = [
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    0.0,
    -0.0,
    f32::from_bits(1),
    -f32::from_bits(1),
    f32::MIN_POSITIVE,
    -f32::MIN_POSITIVE,
    f32::MAX,
    -f32::MAX,
    1.0,
    -1.0,
    0.5,
    -0.5,
    2_147_483_648.0,
    -2_147_483_648.0,
];
const INT_EDGES: [i32; 9] = [i32::MIN, i32::MAX, -1, 0, 1, i32::MIN + 1, i32::MAX - 1, 31, -31];
const LONG_EDGES: [i64; 7] = [i64::MIN, i64::MAX, -1, 0, 1, i64::MIN + 1, i64::MAX - 1];

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(STEP);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn next_i32(&mut self) -> i32 {
        self.next_u64() as i32
    }

    fn next_f64(&mut self) -> f64 {
        // Keep random coverage finite; the explicit edge list still exercises
        // NaN, infinities, signed zero, subnormals, and numeric extremes.
        let unit = (self.next_u64() >> 11) as f64 * (1.0 / 4_503_599_627_370_496.0);
        unit * 2.0 - 1.0
    }

    fn next_f32(&mut self) -> f32 {
        let unit = ((self.next_u64() as u32) >> 8) as f32 * (1.0 / 8_388_608.0);
        unit * 2.0 - 1.0
    }
}

fn d(random: &mut SplitMix64, index: usize) -> f64 {
    if index < DOUBLE_EDGES.len() {
        DOUBLE_EDGES[index]
    } else {
        random.next_f64()
    }
}

fn f(random: &mut SplitMix64, index: usize) -> f32 {
    if index < FLOAT_EDGES.len() {
        FLOAT_EDGES[index]
    } else {
        random.next_f32()
    }
}

fn i(random: &mut SplitMix64, index: usize) -> i32 {
    if index < INT_EDGES.len() {
        INT_EDGES[index]
    } else {
        random.next_i32()
    }
}

fn l(random: &mut SplitMix64, index: usize) -> i64 {
    if index < LONG_EDGES.len() {
        LONG_EDGES[index]
    } else {
        random.next_u64() as i64
    }
}

fn read_i32(reader: &mut impl Read) -> i32 {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes).unwrap();
    i32::from_be_bytes(bytes)
}

fn read_u32(reader: &mut impl Read) -> u32 {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes).unwrap();
    u32::from_be_bytes(bytes)
}

fn read_i64(reader: &mut impl Read) -> i64 {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes).unwrap();
    i64::from_be_bytes(bytes)
}

fn read_u64(reader: &mut impl Read) -> u64 {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes).unwrap();
    u64::from_be_bytes(bytes)
}

#[derive(Default)]
struct Diff {
    count: u64,
    first: Option<(usize, u64, u64)>,
}

impl Diff {
    fn check(&mut self, sample: usize, actual: u64, expected: u64) {
        if actual != expected {
            self.count += 1;
            self.first.get_or_insert((sample, actual, expected));
        }
    }
}

fn report(name: &str, diff: &Diff) {
    eprintln!("{name} mismatches={}", diff.count);
    if let Some((sample, actual, expected)) = diff.first {
        eprintln!("  first sample={sample} actual={actual:016x} expected={expected:016x}");
    }
}

fn mth_seed(group: u64) -> u64 {
    SEED.wrapping_add(STEP.wrapping_mul(group))
}

fn random_range_min(random: &mut SplitMix64, index: usize) -> i32 {
    const MINS: [i32; 8] = [i32::MIN, i32::MAX, i32::MIN, i32::MAX - 1, -1, 0, -100_000, 100_000];
    if index < MINS.len() {
        MINS[index]
    } else {
        random.next_i32() % 100_000
    }
}

fn random_range_max(random: &mut SplitMix64, index: usize, min: i32) -> i32 {
    const WIDTHS: [i32; 8] = [0, 0, 1, 1, 2, 0, 100_000, 100_000];
    if index < WIDTHS.len() {
        min.wrapping_add(WIDTHS[index])
    } else {
        min.wrapping_add((random.next_i32() % 100_000).abs())
    }
}

fn check_rng_int(reader: &mut impl Read, count: usize, inclusive: bool) -> [Diff; 2] {
    let mut inputs = SplitMix64::new(mth_seed(if inclusive { 16 } else { 15 }));
    let mut random = LegacyRandomSource::new(mth_seed(if inclusive { 26 } else { 25 }) as i64);
    let mut diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..count {
        let min = random_range_min(&mut inputs, index);
        let max = random_range_max(&mut inputs, index, min);
        let actual = if inclusive {
            mth::random_between_inclusive(&mut random, min, max)
        } else {
            mth::next_int(&mut random, min, max)
        };
        let expected = read_i32(reader);
        diffs[0].check(index, actual as u32 as u64, expected as u32 as u64);
        let post_actual = random.next_int();
        let post_expected = read_i32(reader);
        diffs[1].check(index, post_actual as u32 as u64, post_expected as u32 as u64);
    }
    diffs
}

#[test]
fn mth_matches_vanilla_fixture() {
    let path = match std::env::var_os("GAIUS_FEATURES_MTH_FIXTURE") {
        Some(path) => PathBuf::from(path),
        None => match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
            Some(directory) => PathBuf::from(directory).join("mth.bin"),
            None => {
                eprintln!("skipping Mth JVM fixture test: fixture env var is unset");
                return;
            }
        },
    };
    let file = File::open(&path).unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    assert_eq!(read_u32(&mut reader), 0x4d54_4831, "MTH1 magic");
    let unary_count = read_u32(&mut reader) as usize;
    let trig_count = read_u32(&mut reader) as usize;
    assert!(unary_count > 0 && trig_count > 0);

    let mut total_mismatches = 0u64;
    macro_rules! record {
        ($name:literal, $diff:expr) => {{
            let diff = $diff;
            report($name, &diff);
            total_mismatches += diff.count;
        }};
    }

    let mut random = SplitMix64::new(mth_seed(1));
    let mut diffs: [Diff; 11] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let value = d(&mut random, index);
        diffs[0].check(
            index,
            mth::floor(value) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[1].check(
            index,
            mth::ceil(value) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[2].check(index, mth::lfloor(value) as u64, read_i64(&mut reader) as u64);
        diffs[3].check(index, mth::frac(value).to_bits(), read_u64(&mut reader));
        diffs[4].check(index, mth::abs_f64(value).to_bits(), read_u64(&mut reader));
        diffs[5].check(index, mth::square(value).to_bits(), read_u64(&mut reader));
        diffs[6].check(
            index,
            mth::sin(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[7].check(
            index,
            mth::cos(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[8].check(index, mth::inv_sqrt(value).to_bits(), read_u64(&mut reader));
        let as_float = value as f32;
        diffs[9].check(
            index,
            mth::sqrt(as_float).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[10].check(
            index,
            mth::inv_sqrt_f32(as_float).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in [
        "floor_f64",
        "ceil_f64",
        "lfloor",
        "frac_f64",
        "abs_f64",
        "square_f64",
        "sin_f64",
        "cos_f64",
        "inv_sqrt_f64",
        "sqrt_f32_from_f64",
        "inv_sqrt_f32_from_f64",
    ]
    .into_iter()
    .zip(diffs)
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(2));
    let mut diffs: [Diff; 9] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let value = f(&mut random, index);
        diffs[0].check(
            index,
            mth::floor_f32(value) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[1].check(
            index,
            mth::ceil_f32(value) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[2].check(
            index,
            mth::sqrt(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[3].check(
            index,
            mth::frac_f32(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[4].check(
            index,
            mth::abs_f32(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[5].check(
            index,
            mth::square_f32(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[6].check(
            index,
            mth::inv_sqrt_f32(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[7].check(
            index,
            mth::smoothstep_f32(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[8].check(
            index,
            mth::wrap_degrees(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in [
        "floor_f32",
        "ceil_f32",
        "sqrt_f32",
        "frac_f32",
        "abs_f32",
        "square_f32",
        "inv_sqrt_f32",
        "smoothstep_f32",
        "wrap_degrees_f32",
    ]
    .into_iter()
    .zip(diffs)
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(3));
    let mut diffs: [Diff; 4] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let a = d(&mut random, index);
        let b = d(&mut random, index + 1);
        let c = d(&mut random, index + 2);
        let actual = [
            mth::lerp(a, b, c),
            mth::clamp_f64(a, b, c),
            mth::clamped_lerp(a, b, c),
            mth::inverse_lerp(a, b, c),
        ];
        for (slot, actual) in diffs.iter_mut().zip(actual) {
            slot.check(index, actual.to_bits(), read_u64(&mut reader));
        }
    }
    for (name, diff) in ["lerp_f64", "clamp_f64", "clamped_lerp_f64", "inverse_lerp_f64"]
        .into_iter()
        .zip(diffs)
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(4));
    let mut diffs: [Diff; 4] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let a = f(&mut random, index);
        let b = f(&mut random, index + 1);
        let c = f(&mut random, index + 2);
        let actual = [
            mth::lerp_f32(a, b, c),
            mth::clamp_f32(a, b, c),
            mth::clamped_lerp_f32(a, b, c),
            mth::inverse_lerp_f32(a, b, c),
        ];
        for (slot, actual) in diffs.iter_mut().zip(actual) {
            slot.check(index, actual.to_bits() as u64, read_i32(&mut reader) as u32 as u64);
        }
    }
    for (name, diff) in ["lerp_f32", "clamp_f32", "clamped_lerp_f32", "inverse_lerp_f32"]
        .into_iter()
        .zip(diffs)
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(5));
    let mut diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let a = d(&mut random, index);
        let b = d(&mut random, index + 1);
        let c = d(&mut random, index + 2);
        let e = d(&mut random, index + 3);
        let g = d(&mut random, index + 4);
        diffs[0].check(index, mth::clamped_map(a, b, c, e, g).to_bits(), read_u64(&mut reader));
        diffs[1].check(index, mth::map(a, b, c, e, g).to_bits(), read_u64(&mut reader));
    }
    for (name, diff) in ["clamped_map_f64", "map_f64"].into_iter().zip(diffs) {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(6));
    let mut diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let a = f(&mut random, index);
        let b = f(&mut random, index + 1);
        let c = f(&mut random, index + 2);
        let e = f(&mut random, index + 3);
        let g = f(&mut random, index + 4);
        diffs[0].check(
            index,
            mth::clamped_map_f32(a, b, c, e, g).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[1].check(
            index,
            mth::map_f32(a, b, c, e, g).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in ["clamped_map_f32", "map_f32"].into_iter().zip(diffs) {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(7));
    let mut diff = Diff::default();
    for index in 0..unary_count {
        let values = [
            d(&mut random, index),
            d(&mut random, index + 1),
            d(&mut random, index + 2),
            d(&mut random, index + 3),
            d(&mut random, index + 4),
            d(&mut random, index + 5),
        ];
        diff.check(
            index,
            mth::lerp2(values[0], values[1], values[2], values[3], values[4], values[5]).to_bits(),
            read_u64(&mut reader),
        );
    }
    record!("lerp2_double", diff);

    let mut random = SplitMix64::new(mth_seed(8));
    let mut diff = Diff::default();
    for index in 0..unary_count {
        let values = [
            f(&mut random, index),
            f(&mut random, index + 1),
            f(&mut random, index + 2),
            f(&mut random, index + 3),
            f(&mut random, index + 4),
            f(&mut random, index + 5),
        ];
        diff.check(
            index,
            noise_float::lerp2(values[0], values[1], values[2], values[3], values[4], values[5]).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    record!("lerp2_float", diff);

    let mut random = SplitMix64::new(mth_seed(9));
    let mut diff = Diff::default();
    for index in 0..unary_count {
        let values = [
            d(&mut random, index),
            d(&mut random, index + 1),
            d(&mut random, index + 2),
            d(&mut random, index + 3),
            d(&mut random, index + 4),
            d(&mut random, index + 5),
            d(&mut random, index + 6),
            d(&mut random, index + 7),
            d(&mut random, index + 8),
            d(&mut random, index + 9),
            d(&mut random, index + 10),
        ];
        diff.check(
            index,
            mth::lerp3(
                values[0], values[1], values[2], values[3], values[4], values[5], values[6], values[7], values[8],
                values[9], values[10],
            )
            .to_bits(),
            read_u64(&mut reader),
        );
    }
    record!("lerp3_double", diff);

    let mut random = SplitMix64::new(mth_seed(10));
    let mut diff = Diff::default();
    for index in 0..unary_count {
        let values = [
            f(&mut random, index),
            f(&mut random, index + 1),
            f(&mut random, index + 2),
            f(&mut random, index + 3),
            f(&mut random, index + 4),
            f(&mut random, index + 5),
            f(&mut random, index + 6),
            f(&mut random, index + 7),
            f(&mut random, index + 8),
            f(&mut random, index + 9),
            f(&mut random, index + 10),
        ];
        diff.check(
            index,
            noise_float::lerp3(
                values[0], values[1], values[2], values[3], values[4], values[5], values[6], values[7], values[8],
                values[9], values[10],
            )
            .to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    record!("lerp3_float", diff);

    let mut random = SplitMix64::new(mth_seed(11));
    let mut diffs: [Diff; 3] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let value = i(&mut random, index);
        let min = i(&mut random, index + 1);
        let max = i(&mut random, index + 2);
        diffs[0].check(
            index,
            mth::abs_i32(value) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[1].check(
            index,
            mth::square_i32(value) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[2].check(
            index,
            mth::clamp_i32(value, min, max) as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in ["abs_i32", "square_i32", "clamp_i32"].into_iter().zip(diffs) {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(12));
    let mut diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let value = l(&mut random, index);
        let min = l(&mut random, index + 1);
        let max = l(&mut random, index + 2);
        diffs[0].check(index, mth::abs_i64(value) as u64, read_i64(&mut reader) as u64);
        diffs[1].check(
            index,
            mth::clamp_i64(value, min, max) as u64,
            read_i64(&mut reader) as u64,
        );
    }
    for (name, diff) in ["abs_i64", "clamp_i64"].into_iter().zip(diffs) {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut random = SplitMix64::new(mth_seed(13));
    let mut diff = Diff::default();
    for index in 0..unary_count {
        let x = i(&mut random, index);
        let y = i(&mut random, index + 1);
        let z = i(&mut random, index + 2);
        diff.check(index, mth::get_seed(x, y, z) as u64, read_i64(&mut reader) as u64);
    }
    record!("get_seed", diff);

    let actual_table = mth::sin_table();
    assert_eq!(read_i32(&mut reader), 65_536, "Mth sine table length");
    let mut table_diff = Diff::default();
    for (index, actual) in actual_table.iter().enumerate() {
        table_diff.check(index, actual.to_bits() as u64, read_i32(&mut reader) as u32 as u64);
    }
    record!("sin_table", table_diff);

    let mut random = SplitMix64::new(mth_seed(14));
    let mut trig_diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..trig_count {
        let value = d(&mut random, index);
        trig_diffs[0].check(
            index,
            mth::sin(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        trig_diffs[1].check(
            index,
            mth::cos(value).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in ["sin_random_angles", "cos_random_angles"].into_iter().zip(trig_diffs) {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    for (name, diff) in
        ["next_int", "next_int_rng_state"]
            .into_iter()
            .zip(check_rng_int(&mut reader, unary_count, false))
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }
    for (name, diff) in ["random_between_inclusive", "random_between_inclusive_rng_state"]
        .into_iter()
        .zip(check_rng_int(&mut reader, unary_count, true))
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut input_random = SplitMix64::new(mth_seed(17));
    let mut world_random = LegacyRandomSource::new(mth_seed(27) as i64);
    let mut diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let min = f(&mut input_random, index);
        let max = f(&mut input_random, index + 1);
        diffs[0].check(
            index,
            mth::random_between(&mut world_random, min, max).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[1].check(
            index,
            world_random.next_int() as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in ["random_between_f32", "random_between_f32_rng_state"]
        .into_iter()
        .zip(diffs)
    {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut input_random = SplitMix64::new(mth_seed(18));
    let mut world_random = LegacyRandomSource::new(mth_seed(28) as i64);
    let mut diffs: [Diff; 2] = std::array::from_fn(|_| Diff::default());
    for index in 0..unary_count {
        let mean = f(&mut input_random, index);
        let deviation = f(&mut input_random, index + 1);
        diffs[0].check(
            index,
            mth::normal(&mut world_random, mean, deviation).to_bits() as u64,
            read_i32(&mut reader) as u32 as u64,
        );
        diffs[1].check(
            index,
            world_random.next_int() as u32 as u64,
            read_i32(&mut reader) as u32 as u64,
        );
    }
    for (name, diff) in ["normal_f32", "normal_f32_rng_state"].into_iter().zip(diffs) {
        report(name, &diff);
        total_mismatches += diff.count;
    }

    let mut trailer = [0];
    assert_eq!(reader.read(&mut trailer).unwrap(), 0, "unexpected Mth fixture trailer");
    if std::env::var_os("GAIUS_FEATURES_EXPECT_BIG").is_some() {
        assert!(unary_count >= 1_000_000, "expected >=1,000,000 cases per Mth function");
        assert!(trig_count >= 10_000_000, "expected >=10,000,000 random angles");
    }
    eprintln!("mth_unary_cases_per_group={unary_count} trig_angles={trig_count} total_mismatches={total_mismatches}");
    assert_eq!(
        total_mismatches,
        0,
        "all Mth outputs must bit-match vanilla; native Math backend is {}",
        if cfg!(target_arch = "wasm32") { "wasm" } else { "native" }
    );
}
