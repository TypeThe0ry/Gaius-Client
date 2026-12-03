use gaius_noise::random::{RandomKind, XoroshiroRandom};
use gaius_worldgen::features::random::{
    BitRandom, LegacyRandomSource, MarsagliaPolarGaussian, RngTrace, WorldgenRandom, XoroshiroRandomSource,
};
use std::io::BufRead;

#[derive(Clone)]
struct Recorded<T> {
    inner: T,
    trace: RngTrace,
}

impl<T: BitRandom> Recorded<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            trace: RngTrace::default(),
        }
    }
}

impl<T: BitRandom> BitRandom for Recorded<T> {
    fn next_bits_raw(&mut self, bits: u32) -> i32 {
        let value = self.inner.next_bits_raw(bits);
        self.trace.record(bits, value);
        value
    }

    fn gaussian_state(&mut self) -> &mut gaius_worldgen::features::random::MarsagliaPolarGaussian {
        self.inner.gaussian_state()
    }
}

#[derive(Clone)]
struct RecordedXoroshiro {
    actual: XoroshiroRandomSource,
    shadow: XoroshiroRandom,
    trace: RngTrace,
    gaussian_cache: Option<f64>,
    unused_gaussian: MarsagliaPolarGaussian,
}

impl RecordedXoroshiro {
    fn new(seed: i64) -> Self {
        Self {
            actual: XoroshiroRandomSource::new(seed),
            shadow: XoroshiroRandom::new(seed),
            trace: RngTrace::default(),
            gaussian_cache: None,
            unused_gaussian: MarsagliaPolarGaussian::default(),
        }
    }

    fn raw_long(&mut self) -> i64 {
        let value = self.shadow.next_long();
        self.trace.record(64, value as i32);
        value
    }

    fn raw_int(&mut self) -> i32 {
        self.raw_long() as i32
    }

    fn raw_int_bound(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let bound_u = bound as u32;
        loop {
            let product = (self.raw_int() as u32 as u64) * bound_u as u64;
            let low = product as u32;
            if low >= bound_u || low >= bound_u.wrapping_neg() % bound_u {
                return (product >> 32) as i32;
            }
        }
    }

    fn raw_float(&mut self) -> f32 {
        ((self.raw_long() as u64 >> 40) as u32) as f32 * 5.9604645E-8f32
    }

    fn raw_double(&mut self) -> f64 {
        (self.raw_long() as u64 >> 11) as f64 * 1.1102230246251565E-16
    }

    fn assert_state_aligned(&self, action: &str) {
        let mut actual = self.actual.clone();
        let mut shadow = self.shadow.clone();
        assert_eq!(
            actual.next_long(),
            shadow.next_long(),
            "standalone Xoroshiro raw stream diverged before {action}"
        );
    }
}

impl BitRandom for RecordedXoroshiro {
    fn next_bits_raw(&mut self, bits: u32) -> i32 {
        (self.raw_long() as u64 >> (64 - bits)) as i32
    }

    fn next_int(&mut self) -> i32 {
        let actual = self.actual.next_int();
        let shadow = self.raw_int();
        assert_eq!(actual, shadow, "standalone Xoroshiro nextInt");
        actual
    }

    fn next_int_bound(&mut self, bound: i32) -> i32 {
        let actual = self.actual.next_int_bound(bound);
        let shadow = self.raw_int_bound(bound);
        assert_eq!(actual, shadow, "standalone Xoroshiro nextInt(bound)");
        actual
    }

    fn next_long(&mut self) -> i64 {
        let actual = self.actual.next_long();
        let shadow = self.raw_long();
        assert_eq!(actual, shadow, "standalone Xoroshiro nextLong");
        actual
    }

    fn next_boolean(&mut self) -> bool {
        let actual = self.actual.next_boolean();
        let shadow = self.raw_long() & 1 != 0;
        assert_eq!(actual, shadow, "standalone Xoroshiro nextBoolean");
        actual
    }

    fn next_float(&mut self) -> f32 {
        let actual = self.actual.next_float();
        let shadow = self.raw_float();
        assert_eq!(actual.to_bits(), shadow.to_bits(), "standalone Xoroshiro nextFloat");
        actual
    }

    fn next_double(&mut self) -> f64 {
        let actual = self.actual.next_double();
        let shadow = self.raw_double();
        assert_eq!(actual.to_bits(), shadow.to_bits(), "standalone Xoroshiro nextDouble");
        actual
    }

    fn next_gaussian(&mut self) -> f64 {
        let actual = self.actual.next_gaussian();
        let shadow = if let Some(value) = self.gaussian_cache.take() {
            value
        } else {
            loop {
                let x = 2.0 * self.raw_double() - 1.0;
                let y = 2.0 * self.raw_double() - 1.0;
                let radius = x * x + y * y;
                if radius >= 1.0 || radius == 0.0 {
                    continue;
                }
                let scale = gaius_worldgen::features::hostmath::Math::sqrt(
                    -2.0 * gaius_worldgen::features::hostmath::Math::log(radius) / radius,
                );
                self.gaussian_cache = Some(y * scale);
                break x * scale;
            }
        };
        assert_eq!(actual.to_bits(), shadow.to_bits(), "standalone Xoroshiro nextGaussian");
        actual
    }

    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        &mut self.unused_gaussian
    }
}

#[derive(Clone)]
enum Source {
    Worldgen(Recorded<WorldgenRandom>),
    Legacy(Recorded<LegacyRandomSource>),
    Xoroshiro(RecordedXoroshiro),
}

impl Source {
    fn new(kind: &str, seed: i64) -> Self {
        match kind {
            "WL" => Self::Worldgen(Recorded::new(WorldgenRandom::with_kind(RandomKind::Legacy, seed))),
            "WX" => Self::Worldgen(Recorded::new(WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed))),
            "L" => Self::Legacy(Recorded::new(LegacyRandomSource::new(seed))),
            "X" => Self::Xoroshiro(RecordedXoroshiro::new(seed)),
            other => panic!("unknown source kind {other:?}"),
        }
    }

    fn result(&mut self, action: &str, args: &str) -> String {
        let parsed: Vec<i64> = if args == "-" {
            Vec::new()
        } else {
            args.split(',').map(|part| part.parse().unwrap()).collect()
        };
        macro_rules! run_bits {
            ($random:expr) => {{
                let random = $random;
                match action {
                    "next_int" => BitRandom::next_int(random).to_string(),
                    "next_int_bound" => BitRandom::next_int_bound(random, parsed[0] as i32).to_string(),
                    "next_int_range" => {
                        BitRandom::next_int_range(random, parsed[0] as i32, parsed[1] as i32).to_string()
                    }
                    "next_int_inclusive" => {
                        BitRandom::next_int_between_inclusive(random, parsed[0] as i32, parsed[1] as i32).to_string()
                    }
                    "next_long" => BitRandom::next_long(random).to_string(),
                    "next_boolean" => (BitRandom::next_boolean(random) as u8).to_string(),
                    "next_float" => format!("{:08x}", BitRandom::next_float(random).to_bits()),
                    "next_double" => format!("{:016x}", BitRandom::next_double(random).to_bits()),
                    "triangle" => format!(
                        "{:016x}",
                        BitRandom::triangle(random, parsed[0] as f64, parsed[1] as f64).to_bits()
                    ),
                    "next_gaussian" => {
                        let value = BitRandom::next_gaussian(random);
                        assert!(value.is_finite(), "Gaussian sample should be finite");
                        format!("{:016x}", value.to_bits())
                    }
                    "consume_count" => {
                        BitRandom::consume_count(random, parsed[0] as i32);
                        "void".to_owned()
                    }
                    "set_seed" => {
                        random.inner.set_seed(parsed[0]);
                        "void".to_owned()
                    }
                    other => panic!("unknown operation {other:?}"),
                }
            }};
        }
        match self {
            Self::Worldgen(random) => match action {
                "decoration_seed" => {
                    let seed = parsed[0];
                    random.inner.set_seed(seed);
                    let a = BitRandom::next_long(random) | 1;
                    let b = BitRandom::next_long(random) | 1;
                    let result = (parsed[1] as i32 as i64)
                        .wrapping_mul(a)
                        .wrapping_add((parsed[2] as i32 as i64).wrapping_mul(b))
                        ^ seed;
                    random.inner.set_seed(result);
                    result.to_string()
                }
                "feature_seed" => {
                    random
                        .inner
                        .set_feature_seed(parsed[0], parsed[1] as i32, parsed[2] as i32);
                    "void".to_owned()
                }
                "large_feature_seed" => {
                    let seed = parsed[0];
                    random.inner.set_seed(seed);
                    let a = BitRandom::next_long(random);
                    let b = BitRandom::next_long(random);
                    let result =
                        (parsed[1] as i32 as i64).wrapping_mul(a) ^ (parsed[2] as i32 as i64).wrapping_mul(b) ^ seed;
                    random.inner.set_seed(result);
                    "void".to_owned()
                }
                "large_feature_salt" => {
                    random.inner.set_large_feature_with_salt(
                        parsed[0],
                        parsed[1] as i32,
                        parsed[2] as i32,
                        parsed[3] as i32,
                    );
                    "void".to_owned()
                }
                _ => run_bits!(random),
            },
            Self::Legacy(random) => {
                if matches!(
                    action,
                    "decoration_seed" | "feature_seed" | "large_feature_seed" | "large_feature_salt"
                ) {
                    panic!("worldgen operation applied to standalone Legacy source");
                }
                run_bits!(random)
            }
            Self::Xoroshiro(random) => {
                random.assert_state_aligned(action);
                match action {
                    "next_int" => BitRandom::next_int(random).to_string(),
                    "next_int_bound" => BitRandom::next_int_bound(random, parsed[0] as i32).to_string(),
                    "next_int_range" => {
                        BitRandom::next_int_range(random, parsed[0] as i32, parsed[1] as i32).to_string()
                    }
                    "next_int_inclusive" => {
                        BitRandom::next_int_between_inclusive(random, parsed[0] as i32, parsed[1] as i32).to_string()
                    }
                    "next_long" => BitRandom::next_long(random).to_string(),
                    "next_boolean" => (BitRandom::next_boolean(random) as u8).to_string(),
                    "next_float" => format!("{:08x}", BitRandom::next_float(random).to_bits()),
                    "next_double" => format!("{:016x}", BitRandom::next_double(random).to_bits()),
                    "triangle" => format!(
                        "{:016x}",
                        BitRandom::triangle(random, parsed[0] as f64, parsed[1] as f64).to_bits()
                    ),
                    "next_gaussian" => {
                        let value = BitRandom::next_gaussian(random);
                        assert!(value.is_finite(), "Gaussian sample should be finite");
                        format!("{:016x}", value.to_bits())
                    }
                    "consume_count" => {
                        for _ in 0..parsed[0] {
                            random.next_int();
                        }
                        "void".to_owned()
                    }
                    "set_seed" => {
                        random.actual.set_seed(parsed[0]);
                        random.shadow.set_seed(parsed[0]);
                        random.gaussian_cache = None;
                        random.unused_gaussian.reset();
                        "void".to_owned()
                    }
                    other => panic!("operation {other:?} is unsupported for Xoroshiro source"),
                }
            }
        }
    }

    fn count(&self) -> String {
        match self {
            Self::Worldgen(random) => random.inner.count().to_string(),
            Self::Legacy(random) => random.trace.draws.to_string(),
            Self::Xoroshiro(random) => random.trace.draws.to_string(),
        }
    }

    fn hash(&self) -> String {
        match self {
            Self::Worldgen(random) => format!("{:016x}", random.trace.hash),
            Self::Legacy(random) => format!("{:016x}", random.trace.hash),
            Self::Xoroshiro(random) => format!("{:016x}", random.trace.hash),
        }
    }

    fn trace_draws(&self) -> Option<u64> {
        match self {
            Self::Worldgen(random) => Some(random.trace.draws),
            Self::Legacy(random) => Some(random.trace.draws),
            Self::Xoroshiro(random) => Some(random.trace.draws),
        }
    }
}

#[test]
fn rng_operations_match_vanilla_jvm_fixture() {
    let Ok(path) = std::env::var("GAIUS_FEATURES_FIXTURES") else {
        eprintln!("skipping JVM fixture test: GAIUS_FEATURES_FIXTURES is unset");
        return;
    };
    let fixture_path = std::env::var("GAIUS_FEATURES_RANDOM_FIXTURE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new(&path).join("random-sequence.tsv"));
    let fixture = std::fs::File::open(&fixture_path).expect("open random source fixture");
    let fixture = std::io::BufReader::new(fixture);
    let mut source: Option<Source> = None;
    let mut stale_gaussian_expected: Option<String> = None;
    let mut stale_gaussian_count: Option<String> = None;
    let mut stale_gaussian_hash: Option<String> = None;
    let mut forced_gaussian_stage = 255u8;
    let mut current_kind = String::new();
    let mut compared = 0usize;
    let mut sequences = 0usize;
    let mut pending_gaussian_reseeds = 0usize;
    let mut decoration_seed_calls = 0u64;
    let mut feature_seed_calls = 0u64;
    let mut large_feature_seed_calls = 0u64;
    let mut large_feature_salt_calls = 0u64;
    let mut decoration_min_seed_cases = 0u64;
    let mut feature_min_seed_cases = 0u64;
    let mut large_min_seed_cases = 0u64;
    let mut salted_min_seed_cases = 0u64;
    let mut set_seed_min_cases = 0u64;
    let mut extreme_coordinate_cases = 0u64;
    let mut traced_raw_draws = 0u64;
    let mut xoroshiro_operation_rows = 0u64;
    let mut line_index = 0usize;
    for line in fixture.lines() {
        line_index += 1;
        let line = line.expect("read fixture line");
        let fields: Vec<_> = line.split('\t').collect();
        match fields[0] {
            "S" => {
                assert_eq!(fields.len(), 3, "sequence header at line {}", line_index + 1);
                source = Some(Source::new(fields[1], fields[2].parse().unwrap()));
                current_kind = fields[1].to_owned();
                stale_gaussian_expected = None;
                stale_gaussian_count = None;
                stale_gaussian_hash = None;
                forced_gaussian_stage = if fields[1].starts_with('W') { 0 } else { 255 };
                sequences += 1;
            }
            "O" => {
                assert_eq!(fields.len(), 6, "operation at line {}", line_index + 1);
                let state = source.as_mut().expect("operation follows sequence header");
                let draws_before = state.trace_draws();
                if current_kind == "X" {
                    xoroshiro_operation_rows += 1;
                }
                if current_kind.starts_with('W') {
                    match fields[1] {
                        "decoration_seed" => {
                            decoration_seed_calls += 1;
                            if fields[2].split(',').next().unwrap().parse::<i64>().unwrap() == i64::MIN {
                                decoration_min_seed_cases += 1;
                            }
                        }
                        "feature_seed" => feature_seed_calls += 1,
                        "large_feature_seed" => large_feature_seed_calls += 1,
                        "large_feature_salt" => large_feature_salt_calls += 1,
                        _ => {}
                    }
                    if matches!(
                        fields[1],
                        "decoration_seed" | "feature_seed" | "large_feature_seed" | "large_feature_salt"
                    ) {
                        let seed_args: Vec<i64> = fields[2]
                            .split(',')
                            .map(|part| part.parse().expect("parse seed operation argument"))
                            .collect();
                        if seed_args.first() == Some(&i64::MIN) {
                            match fields[1] {
                                "feature_seed" => feature_min_seed_cases += 1,
                                "large_feature_seed" => large_min_seed_cases += 1,
                                "large_feature_salt" => salted_min_seed_cases += 1,
                                _ => {}
                            }
                        }
                        if matches!(
                            fields[1],
                            "decoration_seed" | "large_feature_seed" | "large_feature_salt"
                        ) && seed_args.get(1) == Some(&(i32::MIN as i64))
                            && seed_args.get(2) == Some(&(i32::MAX as i64))
                        {
                            extreme_coordinate_cases += 1;
                        }
                    }
                } else if fields[1] == "set_seed" && fields[2] == i64::MIN.to_string() {
                    set_seed_min_cases += 1;
                }
                let actual = state.result(fields[1], fields[2]);
                if fields[1] == "next_gaussian" {
                    assert_eq!(fields[3], "gauss", "Gaussian marker at line {line_index}");
                    if forced_gaussian_stage == 0 {
                        let mut expected = state.clone();
                        // The first sample has just been consumed; the clone's
                        // next sample is the pending half before any reseed.
                        stale_gaussian_expected = Some(expected.result("next_gaussian", "-"));
                        forced_gaussian_stage = 1;
                    } else if forced_gaussian_stage == 2 {
                        assert_eq!(
                            actual,
                            stale_gaussian_expected.as_deref().unwrap(),
                            "pending Gaussian must survive WorldgenRandom feature reseed at line {line_index}"
                        );
                        assert_eq!(
                            state.count(),
                            stale_gaussian_count.as_deref().unwrap(),
                            "cached Gaussian must consume no random draws at line {line_index}"
                        );
                        assert_eq!(
                            state.hash(),
                            stale_gaussian_hash.as_deref().unwrap(),
                            "cached Gaussian must preserve the RNG trace at line {line_index}"
                        );
                        pending_gaussian_reseeds += 1;
                        forced_gaussian_stage = 3;
                    }
                } else if forced_gaussian_stage == 1 && fields[1] == "feature_seed" {
                    assert_eq!(actual, fields[3], "feature reseed at line {line_index}");
                    stale_gaussian_count = Some(state.count());
                    stale_gaussian_hash = Some(state.hash());
                    forced_gaussian_stage = 2;
                } else {
                    assert_eq!(actual, fields[3], "value at line {} ({})", line_index, fields[1]);
                }
                assert_eq!(
                    state.count(),
                    fields[4],
                    "draw count at line {} ({})",
                    line_index + 1,
                    fields[1]
                );
                assert_eq!(
                    state.hash(),
                    fields[5],
                    "trace hash at line {} ({})",
                    line_index + 1,
                    fields[1]
                );
                match (draws_before, state.trace_draws()) {
                    (Some(before), Some(after)) => traced_raw_draws += after.wrapping_sub(before),
                    _ => unreachable!("source trace capability cannot change"),
                }
                compared += 1;
            }
            other => panic!("unknown fixture record {other:?} at line {}", line_index + 1),
        }
    }
    assert!(
        compared >= 2_000,
        "fixture should exercise all source types and operations"
    );
    assert!(
        decoration_min_seed_cases >= 1,
        "fixture must cover i64::MIN decoration seed"
    );
    assert!(feature_min_seed_cases >= 1, "fixture must cover i64::MIN feature seed");
    assert!(
        large_min_seed_cases >= 1,
        "fixture must cover i64::MIN large-feature seed"
    );
    assert!(
        salted_min_seed_cases >= 1,
        "fixture must cover i64::MIN salted large-feature seed"
    );
    assert!(set_seed_min_cases >= 1, "fixture must cover i64::MIN setSeed");
    assert!(
        extreme_coordinate_cases >= 1,
        "fixture must cover i32 coordinate extremes"
    );
    if std::env::var_os("GAIUS_FEATURES_EXPECT_BIG").is_some() {
        assert!(
            sequences >= 20_000,
            "big fixture must contain at least 20,000 sequences"
        );
        assert!(
            compared >= 10_000_000,
            "big fixture must compare at least 10 million operation rows"
        );
        assert!(
            traced_raw_draws >= 10_000_000,
            "big fixture must compare at least 10 million traced raw draws"
        );
        assert!(
            pending_gaussian_reseeds >= 1_000,
            "big fixture must exercise at least 1,000 pending-Gaussian feature reseeds"
        );
        assert!(
            decoration_seed_calls >= 100_000,
            "big fixture must exercise at least 100,000 decoration seeds"
        );
        assert!(
            feature_seed_calls >= 100_000,
            "big fixture must exercise at least 100,000 feature seeds"
        );
        assert!(
            large_feature_seed_calls >= 10_000,
            "big fixture must exercise at least 10,000 large-feature seed calls"
        );
        assert!(
            large_feature_salt_calls >= 10_000,
            "big fixture must exercise at least 10,000 salted large-feature seed calls"
        );
        assert!(
            xoroshiro_operation_rows >= 2_000_000,
            "big fixture must verify standalone Xoroshiro raw traces across its operation rows"
        );
    }
    eprintln!(
        "fixture_sequences={sequences} operation_rows={compared} traced_raw_draws={traced_raw_draws} xoroshiro_operation_rows={xoroshiro_operation_rows} pending_gaussian_feature_reseeds={pending_gaussian_reseeds} decoration_seed_calls={decoration_seed_calls} decoration_min_seed_cases={decoration_min_seed_cases} feature_seed_calls={feature_seed_calls} feature_min_seed_cases={feature_min_seed_cases} large_feature_seed_calls={large_feature_seed_calls} large_min_seed_cases={large_min_seed_cases} large_feature_salt_calls={large_feature_salt_calls} salted_min_seed_cases={salted_min_seed_cases} set_seed_min_cases={set_seed_min_cases} extreme_coordinate_cases={extreme_coordinate_cases}"
    );
}
