//! Config fuzz of the fork C feature types: mutated copies of the real configurations must compile to a rejection or run
//! and decline or place without a panic, and the diff of whatever was written is a valid frame. The iteration count is
//! `GAIUS_FEATURES_FUZZ_C` (default 4000).

use gaius_noise::random::RandomKind;

use super::common::test_support::env;
use crate::features::exec::diff::validate_diff;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot};
use crate::features::exec::testing::fixture_dir;
use crate::features::exec::world::SnapshotWorld;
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
        (self.next() % n as u64) as usize
    }
}

fn count(v: &Value) -> usize {
    1 + match v {
        Value::List(i) => i.iter().map(count).sum(),
        Value::Map(f) => f.iter().map(|(_, x)| count(x)).sum(),
        _ => 0,
    }
}

fn mutate(v: &mut Value, target: &mut usize, rng: &mut Xs) -> bool {
    if *target == 0 {
        match v {
            Value::I32(n) => {
                const X: [i32; 12] = [i32::MIN, -1, 0, 1, 2, 3, 20, 63, 64, 65, 513, i32::MAX];
                *n = X[rng.below(X.len())];
            }
            Value::F32(f) => {
                const X: [f32; 8] = [f32::NAN, f32::INFINITY, -1.0, -0.0, 0.0, 0.5, 1.000_000_1, f32::MAX];
                *f = X[rng.below(X.len())];
            }
            Value::Bool(b) => *b = !*b,
            Value::Str(s) => {
                const X: [&str; 7] = [
                    "",
                    "minecraft:air",
                    "minecraft:water",
                    "minecraft:red_mushroom_block",
                    "minecraft:leaves",
                    "minecraft:stone",
                    "#minecraft:air",
                ];
                *s = X[rng.below(X.len())].to_owned();
            }
            Value::List(items) => match rng.below(3) {
                0 => items.clear(),
                1 => {
                    if let Some(first) = items.first().cloned() {
                        items.push(first);
                    }
                }
                _ => {
                    if !items.is_empty() {
                        items.remove(0);
                    }
                }
            },
            Value::Map(fields) => {
                if !fields.is_empty() && rng.below(2) == 0 {
                    let at = rng.below(fields.len());
                    fields.remove(at);
                } else {
                    fields.push(("foliage_radius".to_owned(), Value::I32(rng.next() as i32)));
                }
            }
            other => *other = Value::Null,
        }
        return true;
    }
    *target -= 1;
    match v {
        Value::List(items) => items.iter_mut().any(|x| mutate(x, target, rng)),
        Value::Map(fields) => fields.iter_mut().any(|(_, x)| mutate(x, target, rng)),
        _ => false,
    }
}

#[test]
fn mutated_fork_c_configs_decline_or_run_but_never_panic() {
    let e = env();
    let frame = std::fs::read(fixture_dir().join("chunk-987654321-1-1.fsn1")).unwrap();
    const TYPES: [&str; 6] = [
        "minecraft:overlay",
        "minecraft:bamboo",
        "minecraft:coral_tree",
        "minecraft:coral_claw",
        "minecraft:huge_red_mushroom",
        "minecraft:huge_brown_mushroom",
    ];
    let seeds: Vec<Value> =
        e.ir.programs
            .nodes
            .iter()
            .filter(|n| n.kind == ProgramKind::Configured)
            .filter(|n| {
                matches!(&n.value, Value::Map(f) if f.iter().any(|(k, v)| k == "type"
                && matches!(v, Value::Str(s) if TYPES.contains(&s.as_str()))))
            })
            .map(|n| n.value.clone())
            .collect();
    assert!(seeds.len() >= 6, "{}", seeds.len());
    let origins = [
        BlockPos::new(20, 40, 20),
        BlockPos::new(16, -64, 16),
        BlockPos::new(31, 319, 31),
        BlockPos::new(-16, 0, -16),
        BlockPos::new(100, 64, 100),
        BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        BlockPos::new(20, i32::MAX, 20),
    ];
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ_C")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4000);
    let mut rng = Xs(0x9e37_79b9_7f4a_7c15);
    let (mut rejected, mut compiled, mut ran, mut declined) = (0usize, 0usize, 0usize, 0usize);
    for i in 0..iterations {
        let mut value = seeds[rng.below(seeds.len())].clone();
        for _ in 0..1 + rng.below(3) {
            let mut target = rng.below(count(&value));
            mutate(&mut value, &mut target, &mut rng);
        }
        match FeatureSlot::compile(e, &value) {
            FeatureSlot::Implemented(f) => {
                compiled += 1;
                let world = SnapshotWorld::decode(&frame, e).unwrap();
                let ctx = FeatureCtx::new(e, &world, None);
                let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, i as i64);
                match f.place(&ctx, &mut random, origins[rng.below(origins.len())]) {
                    Ok(_) => ran += 1,
                    Err(_) => declined += 1,
                }
                validate_diff(&world.encode_diff(0).unwrap().0).unwrap();
            }
            FeatureSlot::NotImplemented(_) | FeatureSlot::Broken(_) => rejected += 1,
        }
    }
    eprintln!(
        "fork C config fuzz: {iterations} mutated configs, {rejected} rejected at compile, {compiled} compiled ({ran} ran, {declined} declined), 0 panics"
    );
    assert!(rejected > 0 && ran > 0);
}
