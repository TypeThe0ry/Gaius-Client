//! The placement modifiers that never read the level (cuboid, random_chance, rarity_filter, count, offset,
//! in_square) against the real vanilla classes: `ModifierGolden.java` applies each to random origins from one
//! `WorldgenRandom` and chains every output position and the draw count into a hash. Default input: the committed
//! fixture; `GAIUS_FEATURES_MODIFIER_GOLDEN` points at a bigger dump.
//!
//! These types occur only inside configured features of the real image (nested placement lists), so the whole-pipeline
//! probe never evaluates them; this is their JVM evidence.

use std::path::PathBuf;

use gaius_noise::random::RandomKind;
use gaius_worldgen::features::exec::placement::{Modifier, PlacementContext};
use gaius_worldgen::features::exec::providers::IntProv;
use gaius_worldgen::features::exec::{ExecEnv, SnapshotWorld};
use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::pos::BlockPos;
use gaius_worldgen::features::random::WorldgenRandom;

const PRIME: u64 = 0x100_0000_01b3;

fn dir() -> PathBuf {
    match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
        Some(d) => PathBuf::from(d).join("wp3"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp3"),
    }
}

struct Xs(u64);
impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (i64::from(hi) - i64::from(lo) + 1) as u64) as i32
    }
}

fn uniform(min: i32, max: i32) -> IntProv {
    IntProv::Uniform { min, max }
}

fn trapezoid(min: i32, max: i32) -> IntProv {
    IntProv::Trapezoid { min, max, plateau: 0 }
}

#[test]
fn level_free_modifiers_match_the_vanilla_classes() {
    let image = std::fs::read(dir().join("gfir-26.3.bin")).unwrap();
    gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&image, "WP3 modifier fixture");
    let env = ExecEnv::new(FeatureIr::decode_complete(&image).unwrap()).unwrap();
    // none of these modifiers reads the world; any world serves for the context
    let world = SnapshotWorld::filled(&env, (0, 0), (-64, 384, 63), env.air, 0, 1).unwrap();
    let ctx = PlacementContext::new(&env, &world, None);
    let path = std::env::var_os("GAIUS_FEATURES_MODIFIER_GOLDEN")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir().join("modifiers.tsv"));
    let text = std::fs::read_to_string(path).expect("modifier golden");
    let mut per_kind = std::collections::BTreeMap::<String, (u64, u64)>::new();
    for (lineno, line) in text.lines().enumerate() {
        let c: Vec<&str> = line.split('\t').collect();
        assert_eq!(c.len(), 7, "line {lineno}");
        let p: Vec<i64> = c[1]
            .split(' ')
            .filter(|t| !t.is_empty())
            .map(|t| t.parse().unwrap())
            .collect();
        let i = |k: usize| p[k] as i32;
        let modifier = match c[0] {
            "cuboid" => Modifier::Cuboid {
                xz: uniform(i(0), i(1)),
                y: uniform(i(2), i(3)),
                edges: i(4) == 1,
                interior: i(5) == 1,
            },
            "random_chance" => Modifier::RandomChance(f32::from_bits(i(0) as u32)),
            "rarity_filter" => Modifier::RarityFilter(i(0)),
            "count" => Modifier::Count(uniform(i(0), i(1))),
            "offset" => Modifier::Offset {
                x: trapezoid(-i(1), i(1)),
                y: uniform(i(0), i(1)),
                z: trapezoid(i(0), -i(0)),
            },
            "in_square" => Modifier::InSquare,
            other => panic!("unknown kind {other}"),
        };
        let seed: i64 = c[2].parse().unwrap();
        let applications: usize = c[3].parse().unwrap();
        let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut outputs = 0u64;
        // the origin stream of the Java side: xorshift seeded with the line's seed
        let mut origins = Xs((seed ^ 0x5DEE_CE66D) as u64);
        for _ in 0..applications {
            let origin = BlockPos::new(
                origins.range(-100, 100),
                origins.range(-64, 320),
                origins.range(-100, 100),
            );
            let mut got = Vec::new();
            modifier.apply(&ctx, &mut rng, origin, &mut got).expect("apply");
            for q in &got {
                for v in [q.x, q.y, q.z] {
                    h = (h ^ (i64::from(v) as u64)).wrapping_mul(PRIME);
                }
            }
            h = (h ^ got.len() as u64).wrapping_mul(PRIME);
            h = (h ^ rng.count() as u64).wrapping_mul(PRIME);
            outputs += got.len() as u64;
        }
        let want_hash = u64::from_str_radix(c[4], 16).unwrap();
        assert_eq!(
            (h, rng.count(), outputs),
            (want_hash, c[5].parse().unwrap(), c[6].parse().unwrap()),
            "line {lineno} {} {}",
            c[0],
            c[1]
        );
        let e = per_kind.entry(c[0].to_owned()).or_default();
        e.0 += applications as u64;
        e.1 += outputs;
    }
    for (k, (a, o)) in &per_kind {
        eprintln!("{k:14} applications={a:8} outputs={o}");
    }
    assert_eq!(per_kind.len(), 6);
}
