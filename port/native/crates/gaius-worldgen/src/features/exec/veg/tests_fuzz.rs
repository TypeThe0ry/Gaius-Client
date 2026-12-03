//! Hardening of the WP6 feature types: mutated configurations of every type in `veg::TYPES` (and wrapped in nested
//! selectors) must compile to a rejection or run and decline or place without a panic; the diff of whatever was written is
//! a valid frame; damaged and truncated frames go through the whole kernel job with the full implemented set; nesting depth
//! and cyclic named references end in an error, never a stack overflow.
//!
//! Counts: `GAIUS_FEATURES_FUZZ_WP6_CONFIGS` (default 20000; the evidence runs use 100000) and
//! `GAIUS_FEATURES_FUZZ_WP6_FRAMES` (default 5000; evidence 50000).

use gaius_noise::random::RandomKind;

use super::TYPES;
use crate::features::exec::diff::validate_diff;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot};
use crate::features::exec::kernel::{Kernel, Mode};
use crate::features::exec::testing::{env, fixture_dir};
use crate::features::exec::world::SnapshotWorld;
use crate::features::exec::{ExecEnv, ExecError};
use crate::features::ir::FeatureIr;
use crate::features::pos::BlockPos;
use crate::features::program::ProgramKind;
use crate::features::random::WorldgenRandom;
use crate::features::value::Value;

struct Xs(u64);

impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn count(v: &Value) -> usize {
    1 + match v {
        Value::List(i) => i.iter().map(count).sum(),
        Value::Map(f) => f.iter().map(|(_, x)| count(x)).sum(),
        _ => 0,
    }
}

fn nodes(v: &Value, out: &mut Vec<Value>) {
    out.push(v.clone());
    match v {
        Value::List(i) => i.iter().for_each(|x| nodes(x, out)),
        Value::Map(f) => f.iter().for_each(|(_, x)| nodes(x, out)),
        _ => {}
    }
}

fn type_of(v: &Value) -> Option<&str> {
    if let Value::Map(f) = v {
        for (k, x) in f {
            if k == "type" {
                if let Value::Str(s) = x {
                    return Some(s.strip_prefix("minecraft:").unwrap_or(s));
                }
            }
        }
    }
    None
}

fn mutate(v: &mut Value, target: &mut usize, rng: &mut Xs, pool: &[Value], strings: &[String]) -> bool {
    if *target == 0 {
        if rng.below(100) < 15 && !pool.is_empty() {
            *v = pool[rng.below(pool.len())].clone();
            return true;
        }
        match v {
            Value::I32(n) => {
                const X: [i32; 14] = [i32::MIN, -1, 0, 1, 2, 3, 7, 20, 63, 64, 65, 513, 65_536, i32::MAX];
                *n = X[rng.below(X.len())];
            }
            Value::I64(n) => *n = [i64::MIN, -1, 0, i64::MAX][rng.below(4)],
            Value::F32(f) => {
                const X: [f32; 9] = [
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    -1.0,
                    -0.0,
                    0.0,
                    0.5,
                    1.000_000_1,
                    f32::MAX,
                ];
                *f = X[rng.below(X.len())];
            }
            Value::F64(f) => {
                const X: [f64; 7] = [f64::NAN, f64::INFINITY, -1.0, 0.0, 0.5, 1e300, -1e300];
                *f = X[rng.below(X.len())];
            }
            Value::Bool(b) => *b = !*b,
            Value::Str(s) => {
                if !strings.is_empty() && rng.below(3) > 0 {
                    *s = strings[rng.below(strings.len())].clone();
                } else {
                    const X: [&str; 9] = [
                        "",
                        "minecraft:air",
                        "minecraft:water",
                        "minecraft:sculk_vein",
                        "minecraft:no_such_block",
                        "#minecraft:no_such_tag",
                        "#minecraft:air",
                        "minecraft:random_selector",
                        "up",
                    ];
                    *s = X[rng.below(X.len())].to_owned();
                }
            }
            Value::List(items) => match rng.below(4) {
                0 => items.clear(),
                1 => {
                    if let Some(first) = items.first().cloned() {
                        for _ in 0..1 + rng.below(40) {
                            items.push(first.clone());
                        }
                    }
                }
                2 => {
                    if !items.is_empty() {
                        items.remove(0);
                    }
                }
                _ => items.push(Value::Null),
            },
            Value::Map(fields) => match rng.below(3) {
                0 if !fields.is_empty() => {
                    let at = rng.below(fields.len());
                    fields.remove(at);
                }
                1 => fields.push(("zz_unknown".to_owned(), Value::I32(rng.next() as i32))),
                _ => fields.clear(),
            },
            other => *other = Value::Str("minecraft:stone".into()),
        }
        return true;
    }
    *target -= 1;
    match v {
        Value::List(items) => items.iter_mut().any(|x| mutate(x, target, rng, pool, strings)),
        Value::Map(fields) => fields.iter_mut().any(|(_, x)| mutate(x, target, rng, pool, strings)),
        _ => false,
    }
}

fn frames() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for dir in ["wp3", "wp4"] {
        let base = fixture_dir().with_file_name(dir);
        for e in std::fs::read_dir(base).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "fsn1") {
                out.push(std::fs::read(p).unwrap());
            }
        }
    }
    out.sort();
    assert!(out.len() >= 6);
    out
}

fn envvar(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[test]
fn mutated_wp6_configs_decline_or_run_but_never_panic() {
    let e = env();
    let frames = frames();
    let mut seeds: Vec<Value> = Vec::new();
    let mut pool: Vec<Value> = Vec::new();
    let mut strings: Vec<String> = Vec::new();
    for n in &e.ir.programs.nodes {
        if n.kind == ProgramKind::Configured {
            nodes(&n.value, &mut pool);
            if type_of(&n.value).is_some_and(|t| TYPES.contains(&t)) {
                seeds.push(n.value.clone());
            }
        }
    }
    for p in &pool {
        if let Value::Str(s) = p {
            if !strings.contains(s) && strings.len() < 4000 {
                strings.push(s.clone());
            }
        }
    }
    pool.retain(|v| matches!(v, Value::Map(_)));
    let types_seen: std::collections::BTreeSet<&str> = seeds.iter().filter_map(type_of).collect();
    assert!(seeds.len() >= 40, "{}", seeds.len());
    let origins = [
        BlockPos::new(4, 64, 4),
        BlockPos::new(20, 40, 20),
        BlockPos::new(16, -64, 16),
        BlockPos::new(31, 319, 31),
        BlockPos::new(-16, 0, -16),
        BlockPos::new(47, 63, 47),
        BlockPos::new(100, 64, 100),
        BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        BlockPos::new(20, i32::MAX, 20),
        BlockPos::new(20, i32::MIN, 20),
    ];
    let iterations = envvar("GAIUS_FEATURES_FUZZ_WP6_CONFIGS", 20_000);
    let trace = std::env::var_os("GAIUS_FEATURES_FUZZ_WP6_TRACE").is_some();
    let mut rng = Xs(0x9e37_79b9_7f4a_7c15);
    let (mut rejected, mut compiled, mut ran, mut declined, mut changed) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut per_type: std::collections::BTreeMap<String, (usize, usize)> = std::collections::BTreeMap::new();
    for i in 0..iterations {
        let mut value = seeds[rng.below(seeds.len())].clone();
        for _ in 0..1 + rng.below(3) {
            let mut target = rng.below(count(&value));
            mutate(&mut value, &mut target, &mut rng, &pool, &strings);
        }
        // a share of the configurations runs as a nested placed feature of a selector, which exercises nested compile
        if rng.below(5) == 0 {
            let inner = Value::Map(vec![
                ("feature".to_owned(), value),
                ("placement".to_owned(), Value::List(vec![])),
            ]);
            value = Value::Map(vec![
                ("features".to_owned(), Value::List(vec![inner])),
                ("type".to_owned(), Value::Str("minecraft:sequence".into())),
            ]);
        }
        let ty = type_of(&value).unwrap_or("?").to_owned();
        let entry = per_type.entry(ty).or_default();
        match FeatureSlot::compile(e, &value) {
            FeatureSlot::Implemented(f) => {
                compiled += 1;
                entry.0 += 1;
                let world = SnapshotWorld::decode(&frames[rng.below(frames.len())], e).unwrap();
                let ctx = FeatureCtx::new(e, &world, None);
                let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, i as i64);
                let origin = origins[rng.below(origins.len())];
                if trace {
                    eprintln!("iteration {i} at {origin:?}: {value:?}");
                }
                match f.place(&ctx, &mut random, origin) {
                    Ok(_) => {
                        ran += 1;
                        entry.1 += 1;
                    }
                    Err(_) => declined += 1,
                }
                let (diff, _) = world.encode_diff(0).unwrap();
                changed += usize::from(!diff.is_empty());
                validate_diff(&diff).unwrap();
            }
            FeatureSlot::NotImplemented(_) | FeatureSlot::Broken(_) => rejected += 1,
        }
    }
    eprintln!(
        "WP6 config fuzz: {iterations} mutated configs over {} types, {rejected} rejected at compile, {compiled} compiled ({ran} ran, {declined} declined), 0 panics, every diff valid",
        types_seen.len()
    );
    for (t, (c, r)) in per_type.iter().filter(|(t, _)| TYPES.contains(&t.as_str())) {
        eprintln!("  {t}: compiled {c}, ran {r}");
    }
    let _ = changed;
    assert!(rejected > 0 && ran > 0 && compiled > iterations / 20);
}

#[test]
fn damaged_frames_go_through_the_whole_kernel_without_panics() {
    let e = env();
    let frames = frames();
    let mut kernel = Kernel::new(e);
    let rounds = envvar("GAIUS_FEATURES_FUZZ_WP6_FRAMES", 5_000);
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let (mut declined, mut valid) = (0usize, 0usize);
    for round in 0..rounds {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let mut g = frames[round % frames.len()].clone();
        match round % 4 {
            0 => g.truncate((state as usize) % g.len()),
            1 => {
                for k in 0..1 + (state >> 50) as usize % 4 {
                    let at = (state.rotate_left(k as u32 * 7) as usize) % g.len();
                    g[at] ^= 1 << ((state >> 40) % 8);
                }
            }
            2 => {
                let at = (state as usize) % 96;
                g[at] = (state >> 20) as u8;
            }
            _ => {
                let at = (state as usize) % g.len();
                let end = (at + 1 + (state >> 32) as usize % 64).min(g.len());
                for b in &mut g[at..end] {
                    *b = (state >> 12) as u8;
                }
            }
        }
        match kernel.run(&g, Mode::Partial, false) {
            Ok(out) => {
                validate_diff(&out.diff).unwrap();
                valid += 1;
            }
            Err(_) => declined += 1,
        }
    }
    eprintln!("WP6 frame fuzz: {rounds} damaged frames, {declined} declined, {valid} ran to a valid diff, 0 panics");
    assert!(declined > rounds / 10 && valid > 0);
    // the kernel is still sound afterwards
    assert!(kernel.run(&frames[0], Mode::Partial, false).is_ok());
}

#[test]
fn deep_nesting_and_cyclic_names_end_in_an_error_not_a_stack_overflow() {
    let e = env();
    // 200 nested inline sequences
    let mut v = Value::Map(vec![
        ("features".to_owned(), Value::List(vec![])),
        ("type".to_owned(), Value::Str("minecraft:sequence".into())),
    ]);
    for _ in 0..200 {
        let placed = Value::Map(vec![
            ("feature".to_owned(), v),
            ("placement".to_owned(), Value::List(vec![])),
        ]);
        v = Value::Map(vec![
            ("features".to_owned(), Value::List(vec![placed])),
            ("type".to_owned(), Value::Str("minecraft:sequence".into())),
        ]);
    }
    assert!(matches!(
        FeatureSlot::compile(e, &v),
        FeatureSlot::Broken(ExecError::Budget(_))
    ));
    // a placed program that names itself: the image still builds and the program is broken (never a recursion)
    let mut ir = FeatureIr::decode_complete(crate::features::exec::testing::canonical_gfir_bytes()).unwrap();
    let name = ir
        .programs
        .nodes
        .iter()
        .find(|n| n.kind == ProgramKind::Placed && n.name.is_some())
        .and_then(|n| n.name.clone())
        .unwrap();
    for n in &mut ir.programs.nodes {
        if n.kind == ProgramKind::Placed && n.name.as_deref() == Some(name.as_str()) {
            n.value = Value::Map(vec![
                (
                    "feature".to_owned(),
                    Value::Map(vec![
                        ("features".to_owned(), Value::List(vec![Value::Str(name.clone())])),
                        ("type".to_owned(), Value::Str("minecraft:sequence".into())),
                    ]),
                ),
                ("placement".to_owned(), Value::List(vec![])),
            ]);
        }
    }
    let cyclic = ExecEnv::new(ir).unwrap();
    let index = cyclic
        .ir
        .programs
        .nodes
        .iter()
        .position(|n| n.kind == ProgramKind::Placed && n.name.as_deref() == Some(name.as_str()))
        .unwrap();
    assert!(
        matches!(cyclic.feature(index), Some(FeatureSlot::Broken(ExecError::Budget(_)))),
        "{:?}",
        cyclic
            .feature(index)
            .map(|f| format!("{f:?}").chars().take(100).collect::<String>())
    );
}
