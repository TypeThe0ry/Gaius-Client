//! Fuzz of the tree package: mutated configurations (every real tree, fallen tree and huge mushroom config of the image as
//! a seed, plus splices between them) and damaged frames through the whole kernel job. Errors and unsupported inputs must
//! decline; nothing may panic and a diff of whatever ran must stay a valid frame.
//! `GAIUS_FEATURES_FUZZ` sets the number of configs (default 2000; the audit run used 100000) and
//! `GAIUS_FEATURES_FUZZ_FRAMES` the number of damaged frames (default 300; the audit run used 50000).

use super::testing::env5;
use super::tests::frame_bytes;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot};
use crate::features::exec::world::SnapshotWorld;
use crate::features::pos::BlockPos;
use crate::features::program::ProgramKind;
use crate::features::random::WorldgenRandom;
use crate::features::value::Value;
use gaius_noise::random::RandomKind;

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

fn count_nodes(v: &Value) -> usize {
    1 + match v {
        Value::List(items) => items.iter().map(count_nodes).sum(),
        Value::Map(fields) => fields.iter().map(|(_, x)| count_nodes(x)).sum(),
        _ => 0,
    }
}

fn nth<'a>(v: &'a Value, target: &mut usize) -> Option<&'a Value> {
    if *target == 0 {
        return Some(v);
    }
    *target -= 1;
    match v {
        Value::List(items) => items.iter().find_map(|x| nth(x, target)),
        Value::Map(fields) => fields.iter().find_map(|(_, x)| nth(x, target)),
        _ => None,
    }
}

const STRINGS: [&str; 14] = [
    "",
    "minecraft:",
    "minecraft:air",
    "minecraft:oak_log",
    "minecraft:oak_leaves",
    "minecraft:water",
    "minecraft:vine",
    "minecraft:tree",
    "minecraft:straight_trunk_placer",
    "minecraft:blob_foliage_placer",
    "minecraft:simple",
    "minecraft:weighted",
    "minecraft:bedrock",
    "minecraft:beehive",
];

/// Replaces the `target`-th node (pre-order) by a mutated value or a spliced subtree.
fn mutate_nth(v: &mut Value, target: &mut usize, rng: &mut Xs, donor: &Value) -> bool {
    if *target == 0 {
        if rng.below(8) == 0 {
            let mut t = rng.below(count_nodes(donor));
            if let Some(x) = nth(donor, &mut t) {
                *v = x.clone();
            }
            return true;
        }
        match v {
            Value::I32(n) => {
                const X: [i32; 17] = [
                    i32::MIN,
                    -1,
                    0,
                    1,
                    2,
                    3,
                    4,
                    7,
                    8,
                    16,
                    31,
                    32,
                    64,
                    256,
                    1000,
                    i32::MAX - 1,
                    i32::MAX,
                ];
                *n = X[rng.below(X.len())];
            }
            Value::F32(f) => {
                const X: [f32; 8] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0, 0.5, 1.0, 1.5];
                *f = X[rng.below(X.len())];
            }
            Value::Bool(b) => *b = !*b,
            Value::Str(s) => *s = STRINGS[rng.below(STRINGS.len())].to_owned(),
            Value::List(items) => match rng.below(4) {
                0 => items.clear(),
                1 => {
                    if let Some(first) = items.first().cloned() {
                        items.push(first);
                    }
                }
                2 => {
                    if !items.is_empty() {
                        items.remove(0);
                    }
                }
                _ => items.reverse(),
            },
            Value::Map(fields) => match rng.below(3) {
                0 => {
                    if !fields.is_empty() {
                        let at = rng.below(fields.len());
                        fields.remove(at);
                    }
                }
                1 => {
                    if let Some(first) = fields.first().cloned() {
                        fields.push(first);
                    }
                }
                _ => fields.push(("base_height".to_owned(), Value::I32(rng.next() as i32))),
            },
            other => *other = Value::Null,
        }
        return true;
    }
    *target -= 1;
    match v {
        Value::List(items) => items.iter_mut().any(|x| mutate_nth(x, target, rng, donor)),
        Value::Map(fields) => fields.iter_mut().any(|(_, x)| mutate_nth(x, target, rng, donor)),
        _ => false,
    }
}

fn centre_of(name: &str) -> (i32, i32) {
    // chunk-<seed>-<cx>-<cz>.fsn1 / frame-<seed>-<cx>-<cz>.fsn1 (the seed or a chunk coordinate can be negative)
    let stem = name.trim_end_matches(".fsn1");
    let rest = stem.split_once('-').unwrap().1;
    let mut parts: Vec<i32> = Vec::new();
    let mut cur = String::new();
    // skip the seed (the first number, possibly negative)
    let mut seen_seed = false;
    for c in rest.chars() {
        if c == '-' && !cur.is_empty() {
            if seen_seed {
                parts.push(cur.parse().unwrap());
            } else {
                seen_seed = true;
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    parts.push(cur.parse().unwrap());
    (parts[0], parts[1])
}

const FRAMES: [&str; 6] = [
    "chunk-12345-0-0.fsn1",
    "chunk-20260930-3-2.fsn1",
    "chunk-987654321-1-1.fsn1",
    "frame-20260930-6--1.fsn1",
    "frame-31337-301--196.fsn1",
    "frame-99--54-41.fsn1",
];

#[test]
fn mutated_tree_configs_decline_or_run_but_never_panic() {
    let e = env5();
    let seeds: Vec<Value> =
        e.ir.programs
            .nodes
            .iter()
            .filter(|n| n.kind != ProgramKind::Placed)
            .filter_map(|n| match &n.value {
                Value::Map(fields) => fields.iter().find(|(k, _)| k == "type").and_then(|(_, t)| match t {
                    Value::Str(s)
                        if matches!(
                            s.as_str(),
                            "minecraft:tree"
                                | "minecraft:fallen_tree"
                                | "minecraft:huge_red_mushroom"
                                | "minecraft:huge_brown_mushroom"
                        ) =>
                    {
                        Some(n.value.clone())
                    }
                    _ => None,
                }),
                _ => None,
            })
            .collect();
    assert!(seeds.len() >= 40, "{} seed configs", seeds.len());
    let frames: Vec<(Vec<u8>, (i32, i32))> = FRAMES.iter().map(|n| (frame_bytes(n), centre_of(n))).collect();
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2000);
    let mut rng = Xs(0x2545_f491_4f6c_dd1d);
    // rejected at compile (declined or broken), compiled, ran, declined while running
    let mut tally = [0usize; 4];
    for i in 0..iterations {
        let mut value = seeds[rng.below(seeds.len())].clone();
        let donor = seeds[rng.below(seeds.len())].clone();
        for _ in 0..rng.below(4) {
            let mut target = rng.below(count_nodes(&value));
            mutate_nth(&mut value, &mut target, &mut rng, &donor);
        }
        let (frame, (cx, cz)) = &frames[rng.below(frames.len())];
        let origin = match rng.below(12) {
            0 => BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
            1 => BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
            2 => BlockPos::new(cx * 16 + 8, i32::MAX, cz * 16 + 8),
            3 => BlockPos::new(cx * 16 + 8, 319, cz * 16 + 8),
            4 => BlockPos::new(cx * 16 + 8, -64, cz * 16 + 8),
            _ => BlockPos::new(
                cx * 16 - 16 + rng.below(48) as i32,
                -20 + rng.below(160) as i32,
                cz * 16 - 16 + rng.below(48) as i32,
            ),
        };
        match FeatureSlot::compile(e, &value) {
            FeatureSlot::Implemented(f) => {
                tally[1] += 1;
                let world = SnapshotWorld::decode(frame, e).unwrap();
                if world.has_lit_chunk() {
                    continue;
                }
                let ctx = FeatureCtx::new(e, &world, None);
                let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, i as i64);
                match f.place(&ctx, &mut random, origin) {
                    Ok(_) => tally[2] += 1,
                    Err(_) => tally[3] += 1,
                }
                crate::features::exec::diff::validate_diff(&world.encode_diff(0).unwrap().0).unwrap();
            }
            FeatureSlot::NotImplemented(_) | FeatureSlot::Broken(_) => tally[0] += 1,
        }
    }
    eprintln!(
        "mutated tree configs: {iterations} iterations, {} seeds, {} rejected at compile, {} compiled ({} ran, {} declined while running), 0 panics",
        seeds.len(),
        tally[0],
        tally[1],
        tally[2],
        tally[3]
    );
    assert!(tally[2] > iterations / 20, "{tally:?}");
}

#[test]
fn damaged_frames_decline_or_give_a_valid_diff_but_never_panic() {
    use crate::features::exec::kernel::{Kernel, Mode};
    let e = env5();
    let frames: Vec<Vec<u8>> = FRAMES.iter().map(|n| frame_bytes(n)).collect();
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    let mut kernel = Kernel::new(e);
    let mut rng = Xs(0x9e37_79b9_7f4a_7c15);
    let (mut declined, mut ran) = (0usize, 0usize);
    for _ in 0..iterations {
        let mut f = frames[rng.below(frames.len())].clone();
        match rng.below(3) {
            0 => f.truncate(rng.below(f.len())),
            1 => {
                for _ in 0..1 + rng.below(4) {
                    let at = rng.below(f.len());
                    f[at] ^= 1 << rng.below(8);
                }
            }
            _ => {
                let at = rng.below(f.len().min(4096));
                f[at] = rng.next() as u8;
            }
        }
        match kernel.run(&f, Mode::Partial, false) {
            Ok(out) => {
                crate::features::exec::diff::validate_diff(&out.diff).unwrap();
                ran += 1;
            }
            Err(_) => declined += 1,
        }
    }
    eprintln!("damaged frames: {iterations} iterations, {declined} declined, {ran} ran to a valid diff, 0 panics");
    assert!(declined > 0);
}
