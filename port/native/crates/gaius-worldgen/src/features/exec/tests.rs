//! Named unit tests of the placement stage (each mutation hook has at least one named killer here or in the
//! fixture-backed integration test `features_wp3_exec`).

use gaius_noise::random::RandomKind;

use super::env::ExecEnv;
use super::placement::{Modifier, PlacementContext};
use super::placer::FeaturePlacer;
use super::predicate::Pred;
use super::providers::{GenFrame, HeightProv, IntProv, VerticalAnchor};
use super::rng::TracedRandom;
use super::survive::SurviveState;
use super::testing::{env, flat_world, ok, state_of};
use super::testing_wp4::state_with;
use super::world::{SnapshotWorld, WorldView};
use super::{ExecError, Res, HM_MOTION_BLOCKING, HM_OCEAN_FLOOR, HM_WORLD_SURFACE, HM_WORLD_SURFACE_WG};
use crate::features::biome_noise;
use crate::features::pos::BlockPos;
use crate::features::random::{BitRandom, MarsagliaPolarGaussian, WorldgenRandom};
use crate::features::value::Value;

fn rng(seed: i64) -> WorldgenRandom {
    WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed)
}

fn s(v: &str) -> Value {
    Value::Str(v.to_owned())
}

fn map(fields: &[(&str, Value)]) -> Value {
    let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    f.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Map(f)
}

/// A scripted bit source: `next(bits)` returns the scripted values in order (cycling).
struct Script {
    values: Vec<i32>,
    next: usize,
    gaussian: MarsagliaPolarGaussian,
}

impl Script {
    fn new(values: Vec<i32>) -> Self {
        Self {
            values,
            next: 0,
            gaussian: MarsagliaPolarGaussian::default(),
        }
    }
    /// A script making `nextInt(16)` return the given digits in order.
    fn digits16(digits: &[i32]) -> Self {
        Self::new(digits.iter().map(|d| d << 27).collect())
    }
}

impl BitRandom for Script {
    fn next_bits_raw(&mut self, _bits: u32) -> i32 {
        let v = self.values[self.next % self.values.len()];
        self.next += 1;
        v
    }
    fn gaussian_state(&mut self) -> &mut MarsagliaPolarGaussian {
        &mut self.gaussian
    }
}

fn apply_one(m: &Modifier, ctx: &PlacementContext<'_>, r: &mut impl BitRandom, pos: BlockPos) -> Vec<BlockPos> {
    let mut out = Vec::new();
    ok(m.apply(ctx, r, pos, &mut out));
    out
}

fn stone_world(env: &ExecEnv) -> SnapshotWorld {
    flat_world(env, "minecraft:stone", 62)
}

// ----------------------------------------------------------------------------------------------------------------
// modifiers
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn count_consumes_only_provider_draws() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let mut base = rng(1);
    let mut r = TracedRandom::new(&mut base, false);
    let out = apply_one(
        &Modifier::Count(IntProv::Uniform { min: 2, max: 4 }),
        &ctx,
        &mut r,
        BlockPos::new(3, 70, 4),
    );
    assert!((2..=4).contains(&out.len()));
    assert!(out.iter().all(|p| *p == BlockPos::new(3, 70, 4)));
    assert_eq!(r.draws.draws, 1, "one nextInt draw for a uniform count");
}

#[test]
fn in_square_keeps_x_then_z_draw_order() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let mut r = Script::digits16(&[3, 11]);
    let out = apply_one(&Modifier::InSquare, &ctx, &mut r, BlockPos::new(5, 70, 9));
    assert_eq!(
        out,
        vec![BlockPos::new(8, 70, 20)],
        "x = 5 + first draw, z = 9 + second draw"
    );
}

#[test]
fn offset_preserves_provider_sign() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let m = Modifier::Offset {
        x: IntProv::Constant(3),
        y: IntProv::Constant(-2),
        z: IntProv::Constant(5),
    };
    let out = apply_one(&m, &ctx, &mut rng(2), BlockPos::new(10, 70, 10));
    assert_eq!(out, vec![BlockPos::new(13, 68, 15)]);
}

#[test]
fn offset_draws_x_then_y_then_z() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let u = |lo, hi| IntProv::Uniform { min: lo, max: hi };
    let m = Modifier::Offset {
        x: u(0, 15),
        y: u(0, 15),
        z: u(0, 15),
    };
    // nextInt(16) digits (the uniform bound is 16)
    let out = apply_one(&m, &ctx, &mut Script::digits16(&[1, 2, 3]), BlockPos::new(0, 0, 0));
    assert_eq!(out, vec![BlockPos::new(1, 2, 3)]);
}

#[test]
fn height_range_resolves_anchor_without_shifting() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let m = Modifier::HeightRange(HeightProv::Constant(VerticalAnchor::Absolute(70)));
    assert_eq!(
        apply_one(&m, &ctx, &mut rng(3), BlockPos::new(4, 0, 6)),
        vec![BlockPos::new(4, 70, 6)]
    );
    let m = Modifier::HeightRange(HeightProv::Constant(VerticalAnchor::AboveBottom(10)));
    assert_eq!(
        apply_one(&m, &ctx, &mut rng(3), BlockPos::new(4, 0, 6)),
        vec![BlockPos::new(4, -54, 6)]
    );
}

#[test]
fn heightmap_uses_requested_type_and_requires_a_height_above_the_bottom() {
    let e = env();
    let mut w = stone_world(e);
    w.set_heightmap(4, HM_MOTION_BLOCKING, vec![65; 256]).unwrap();
    w.set_heightmap(4, HM_WORLD_SURFACE, vec![-64; 256]).unwrap();
    let ctx = PlacementContext::new(e, &w, None);
    let out = apply_one(
        &Modifier::Heightmap(HM_MOTION_BLOCKING),
        &ctx,
        &mut rng(4),
        BlockPos::new(3, 200, 3),
    );
    assert_eq!(out, vec![BlockPos::new(3, 65, 3)]);
    let out = apply_one(
        &Modifier::Heightmap(HM_WORLD_SURFACE),
        &ctx,
        &mut rng(4),
        BlockPos::new(3, 200, 3),
    );
    assert!(
        out.is_empty(),
        "a column whose first available y is the minimum yields nothing"
    );
}

#[test]
fn rarity_filter_draws_one_float_and_compares_against_one_over_chance() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let mut hits = 0;
    for seed in 0..300 {
        let mut replica = rng(seed);
        let f = replica.next_float();
        let mut base = rng(seed);
        let mut r = TracedRandom::new(&mut base, true);
        let out = apply_one(&Modifier::RarityFilter(4), &ctx, &mut r, BlockPos::new(0, 70, 0));
        assert_eq!(!out.is_empty(), f < 0.25f32, "seed {seed}");
        assert_eq!(r.draws.draws, 1);
        let bits: Vec<u32> = r
            .events
            .as_ref()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                super::trace::Event::Draw { bits, .. } => Some(*bits),
                _ => None,
            })
            .collect();
        assert_eq!(bits, vec![24], "nextFloat() is one 24-bit draw, not nextInt(chance)");
        hits += usize::from(!out.is_empty());
    }
    assert!(
        (40..=110).contains(&hits),
        "about a quarter of 300 draws pass, got {hits}"
    );
}

#[test]
fn random_chance_is_strictly_below_the_f32_threshold() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let mut replica = rng(5);
    let f = replica.next_float();
    // nextFloat() == chance exactly: `<` rejects, a widened or tolerant comparison would not
    let out = apply_one(&Modifier::RandomChance(f), &ctx, &mut rng(5), BlockPos::new(0, 70, 0));
    assert!(out.is_empty());
    let out = apply_one(
        &Modifier::RandomChance(f32::from_bits(f.to_bits() + 1)),
        &ctx,
        &mut rng(5),
        BlockPos::new(0, 70, 0),
    );
    assert_eq!(out.len(), 1);
}

#[test]
fn surface_water_depth_includes_the_maximum_depth() {
    let e = env();
    let mut w = stone_world(e);
    w.set_heightmap(4, HM_OCEAN_FLOOR, vec![60; 256]).unwrap();
    w.set_heightmap(4, HM_WORLD_SURFACE, vec![63; 256]).unwrap();
    // a stale _WG map that would give another answer must not be consulted
    w.set_heightmap(4, HM_WORLD_SURFACE_WG, vec![200; 256]).unwrap();
    let ctx = PlacementContext::new(e, &w, None);
    let p = BlockPos::new(5, 64, 5);
    assert_eq!(
        apply_one(&Modifier::SurfaceWaterDepth(3), &ctx, &mut rng(6), p),
        vec![p],
        "depth == max passes"
    );
    assert!(
        apply_one(&Modifier::SurfaceWaterDepth(2), &ctx, &mut rng(6), p).is_empty(),
        "depth == max + 1 fails"
    );
}

#[test]
fn surface_relative_threshold_is_an_inclusive_i64_window() {
    let e = env();
    let w = stone_world(e); // all heightmaps 63
    let ctx = PlacementContext::new(e, &w, None);
    let m = Modifier::SurfaceRelativeThreshold {
        heightmap: HM_WORLD_SURFACE,
        min: -13,
        max: -2,
    };
    for (y, want) in [(49, false), (50, true), (61, true), (62, false)] {
        let p = BlockPos::new(1, y, 1);
        assert_eq!(!apply_one(&m, &ctx, &mut rng(7), p).is_empty(), want, "y={y}");
    }
    // the defaults (no bounds) must not overflow i32 arithmetic
    let m = Modifier::SurfaceRelativeThreshold {
        heightmap: HM_WORLD_SURFACE,
        min: i32::MIN,
        max: i32::MAX,
    };
    assert_eq!(apply_one(&m, &ctx, &mut rng(7), BlockPos::new(0, -64, 0)).len(), 1);
}

#[test]
fn environment_scan_follows_direction() {
    use crate::features::dir::Direction;
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let air = Pred::MatchingBlockTag {
        off: [0; 3],
        set: e.tag("minecraft:air").unwrap().clone(),
    };
    let solid = Pred::Solid { off: [0; 3] };
    let down = Modifier::EnvironmentScan {
        dir: Direction::Down,
        target: solid.clone(),
        allowed: air.clone(),
        max_steps: 32,
    };
    assert_eq!(
        apply_one(&down, &ctx, &mut rng(8), BlockPos::new(0, 70, 0)),
        vec![BlockPos::new(0, 62, 0)]
    );
    // upward from inside the stone until the first air block
    let up = Modifier::EnvironmentScan {
        dir: Direction::Up,
        target: air,
        allowed: solid,
        max_steps: 32,
    };
    assert_eq!(
        apply_one(&up, &ctx, &mut rng(8), BlockPos::new(0, 50, 0)),
        vec![BlockPos::new(0, 63, 0)]
    );
    // too few steps: the last position is still tested after the loop, but the target is not reached
    let short = Modifier::EnvironmentScan {
        dir: Direction::Down,
        target: Pred::Solid { off: [0; 3] },
        allowed: Pred::True,
        max_steps: 2,
    };
    assert!(apply_one(&short, &ctx, &mut rng(8), BlockPos::new(0, 70, 0)).is_empty());
}

#[test]
fn environment_scan_tests_target_at_exactly_max_steps() {
    use crate::features::dir::Direction;
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let m = Modifier::EnvironmentScan {
        dir: Direction::Down,
        target: Pred::Solid { off: [0; 3] },
        allowed: Pred::True,
        max_steps: 2,
    };
    // EnvironmentScanPlacement.modify tests the final position after the loop.
    assert_eq!(
        apply_one(&m, &ctx, &mut rng(81), BlockPos::new(0, 64, 0)),
        vec![BlockPos::new(0, 62, 0)]
    );
    assert!(apply_one(&m, &ctx, &mut rng(81), BlockPos::new(0, 65, 0)).is_empty());
}

#[test]
fn environment_scan_stops_at_the_build_height_limit() {
    use crate::features::dir::Direction;
    let e = env();
    let w = flat_world(e, "minecraft:stone", -50);
    let ctx = PlacementContext::new(e, &w, None);
    let m = Modifier::EnvironmentScan {
        dir: Direction::Down,
        target: Pred::Solid { off: [0; 3] },
        allowed: Pred::True,
        max_steps: 32,
    };
    assert_eq!(
        apply_one(&m, &ctx, &mut rng(9), BlockPos::new(0, -48, 0)),
        vec![BlockPos::new(0, -50, 0)]
    );
    // the void air below the world is in the air tag: from inside the stone the scan runs out of the build height
    // and must stop before testing the void air at y = -65
    let m = Modifier::EnvironmentScan {
        dir: Direction::Down,
        target: Pred::MatchingBlockTag {
            off: [0; 3],
            set: e.tag("minecraft:air").unwrap().clone(),
        },
        allowed: Pred::True,
        max_steps: 32,
    };
    assert!(apply_one(&m, &ctx, &mut rng(9), BlockPos::new(0, -62, 0)).is_empty());
}

#[test]
fn noise_based_count_follows_the_biome_information_noise() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let m = Modifier::NoiseBasedCount {
        ratio: 160,
        factor: 80.0,
        offset: 0.3,
    };
    let mut distinct = std::collections::BTreeSet::new();
    for (x, z) in [(100, -40), (-500, 321), (7, 7), (1234, -999), (-3000, 40)] {
        let noise = f64::from(biome_noise::information(f64::from(x) / 80.0, f64::from(z) / 80.0));
        let want = ((noise + 0.3) * 160.0).ceil() as i32;
        let out = apply_one(&m, &ctx, &mut rng(10), BlockPos::new(x, 70, z));
        assert_eq!(out.len() as i32, want.max(0), "({x},{z})");
        distinct.insert(want);
    }
    assert!(
        distinct.len() > 2,
        "the sample positions must see different counts: {distinct:?}"
    );
}

#[test]
fn noise_threshold_selects_below_or_above_branch() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let always_below = Modifier::NoiseThresholdCount {
        level: 5.0,
        below: 3,
        above: 7,
    };
    let always_above = Modifier::NoiseThresholdCount {
        level: -5.0,
        below: 3,
        above: 7,
    };
    let p = BlockPos::new(64, 70, 64);
    assert_eq!(apply_one(&always_below, &ctx, &mut rng(11), p).len(), 3);
    assert_eq!(apply_one(&always_above, &ctx, &mut rng(11), p).len(), 7);
}

#[test]
fn noise_threshold_uses_the_vanilla_200_block_noise_scale() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    // JVM BIOME_INFO_NOISE: at (-2000,-1994), noise(x/200,z/200)=0.494792789,
    // while noise(x/100,z/100)=-0.203265041. With level -0.2 only the latter
    // selects below_noise, so a divisor mutant changes this exact result.
    let m = Modifier::NoiseThresholdCount {
        level: -0.2,
        below: 3,
        above: 7,
    };
    assert_eq!(
        apply_one(&m, &ctx, &mut rng(82), BlockPos::new(-2000, 70, -1994)).len(),
        7
    );
}

#[test]
fn cuboid_emits_the_box_with_sizes_sampled_y_then_xz_xz() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    // sizes: y = 1, x = 2, z = 0 (script digits via nextInt(16)... uniform(0..15) draws y, then x, then z)
    let u = || IntProv::Uniform { min: 0, max: 15 };
    let m = Modifier::Cuboid {
        xz: u(),
        y: IntProv::Uniform { min: 0, max: 15 },
        edges: true,
        interior: true,
    };
    let out = apply_one(&m, &ctx, &mut Script::digits16(&[1, 2, 0]), BlockPos::new(10, 20, 30));
    let want: Vec<BlockPos> = (0..=2)
        .flat_map(|x| (0..=1).flat_map(move |y| (0..=0).map(move |z| BlockPos::new(10 + x, 20 + y, 30 + z))))
        .collect();
    assert_eq!(out, want, "x outermost, then y, then z");
}

#[test]
fn cuboid_edge_and_interior_flags() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let sized = |edges, interior| Modifier::Cuboid {
        xz: IntProv::Constant(2),
        y: IntProv::Constant(2),
        edges,
        interior,
    };
    let count = |m: &Modifier| apply_one(m, &ctx, &mut rng(12), BlockPos::new(0, 0, 0)).len();
    assert_eq!(count(&sized(true, true)), 27);
    // 3x3x3 box: 12 edges = 8 corners + 12 edge middles (20), 6 face centres, 1 interior
    assert_eq!(count(&sized(false, false)), 6, "faces only");
    assert_eq!(count(&sized(true, false)), 26, "everything but the interior");
    assert_eq!(count(&sized(false, true)), 7, "face centres and interior");
}

#[test]
fn randomly_selected_draws_the_index_then_runs_that_modifier() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let pick = |dx| Modifier::Offset {
        x: IntProv::Constant(dx),
        y: IntProv::Constant(0),
        z: IntProv::Constant(0),
    };
    let m = Modifier::RandomlySelected(vec![pick(1), pick(2), pick(3)]);
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..60 {
        let mut replica = rng(seed);
        let index = replica.next_int_bound(3);
        let out = apply_one(&m, &ctx, &mut rng(seed), BlockPos::new(0, 70, 0));
        assert_eq!(out, vec![BlockPos::new(index + 1, 70, 0)], "seed {seed}");
        seen.insert(index);
    }
    assert_eq!(seen.len(), 3);
}

#[test]
fn biome_filter_uses_the_real_has_feature_of_the_top_feature() {
    let e = env();
    let biome = e.ir.biomes.biomes[0].global_id;
    let mut w = stone_world(e);
    for qx in -4..8 {
        for qz in -4..8 {
            for qy in -16..80 {
                w.set_quart_biome(qx, qy, qz, biome as u16).unwrap();
            }
        }
    }
    let placed: Vec<usize> = e.ir.programs.placed_indices().collect();
    let has = |p: usize| e.biome_has_feature(biome, p).unwrap();
    let with = placed
        .iter()
        .copied()
        .find(|&p| has(p))
        .expect("a feature the biome has");
    let without = placed.iter().copied().find(|&p| !has(p)).expect("a feature it lacks");
    let pos = BlockPos::new(8, 70, 8);
    let ctx = PlacementContext::new(e, &w, Some(with));
    assert_eq!(apply_one(&Modifier::Biome, &ctx, &mut rng(13), pos), vec![pos]);
    let ctx = PlacementContext::new(e, &w, Some(without));
    assert!(apply_one(&Modifier::Biome, &ctx, &mut rng(13), pos).is_empty());
    // a nested placement has no top feature: the vanilla filter throws, the kernel declines
    let ctx = PlacementContext::new(e, &w, None);
    let mut out = Vec::new();
    assert!(matches!(
        Modifier::Biome.apply(&ctx, &mut rng(13), pos, &mut out),
        Err(ExecError::Config(_))
    ));
}

#[test]
fn biome_lookup_outside_the_snapshot_is_an_error() {
    let e = env();
    let w = stone_world(e);
    assert!(matches!(w.biome(BlockPos::new(-17, 70, 0)), Err(ExecError::Outside(_))));
    assert!(matches!(
        w.state_id(BlockPos::new(32, 70, 0)),
        Err(ExecError::Outside(_))
    ));
    assert!(w.state_id(BlockPos::new(31, 70, 31)).is_ok());
}

// ----------------------------------------------------------------------------------------------------------------
// providers
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn height_trapezoid_plateau_at_or_above_range_draws_once() {
    let frame = GenFrame {
        min_y: -64,
        height: 384,
        sea_level: 63,
    };
    // TrapezoidHeight.sample: plateau >= (max-min) uses one
    // Mth.randomBetweenInclusive(-3, 3). Scripted next(31)=4 gives -3 + 4%7 = 1.
    for plateau in [6, 7] {
        let p = HeightProv::Trapezoid {
            min: VerticalAnchor::Absolute(-3),
            max: VerticalAnchor::Absolute(3),
            plateau,
        };
        let mut r = Script::new(vec![4]);
        assert_eq!(p.sample(&mut r, &frame).unwrap(), 1, "plateau={plateau}");
        assert_eq!(r.next, 1, "plateau={plateau}");
    }
}

#[test]
fn trapezoid_plateau_equal_to_the_range_draws_once() {
    let p = IntProv::Trapezoid {
        min: -3,
        max: 3,
        plateau: 6,
    };
    let mut base = rng(14);
    let mut r = TracedRandom::new(&mut base, false);
    let v = p.sample(&mut r).unwrap();
    assert!((-3..=3).contains(&v));
    assert_eq!(r.draws.draws, 1);
    let p = IntProv::Trapezoid {
        min: -3,
        max: 3,
        plateau: 2,
    };
    let mut base = rng(14);
    let mut r = TracedRandom::new(&mut base, false);
    p.sample(&mut r).unwrap();
    assert_eq!(r.draws.draws, 2, "min + rbi(0, y) + rbi(0, x)");
}

#[test]
fn clamped_normal_uses_the_pending_gaussian_across_calls_and_reseeds() {
    let p = IntProv::ClampedNormal {
        mean: 0.0,
        deviation: 3.0,
        min: -10,
        max: 10,
    };
    let mut base = rng(15);
    let mut r = TracedRandom::new(&mut base, false);
    p.sample(&mut r).unwrap();
    let first = r.draws.draws;
    assert!(
        first >= 4,
        "a Marsaglia pair costs at least four next() draws, got {first}"
    );
    p.sample(&mut r).unwrap();
    assert_eq!(
        r.draws.draws, first,
        "the second sample is the cached half: no new draws"
    );
    // WorldgenRandom.setSeed does not clear it: a feature reseed keeps the pending value
    let mut base = rng(16);
    p.sample(&mut TracedRandom::new(&mut base, false)).unwrap();
    base.set_feature_seed(99, 3, 7);
    let mut r = TracedRandom::new(&mut base, false);
    p.sample(&mut r).unwrap();
    assert_eq!(r.draws.draws, 0);
}

// ----------------------------------------------------------------------------------------------------------------
// the placer
// ----------------------------------------------------------------------------------------------------------------

fn cuboid_2x1x2() -> Modifier {
    Modifier::Cuboid {
        xz: IntProv::Constant(1),
        y: IntProv::Constant(0),
        edges: true,
        interior: true,
    }
}

fn run_placer(mods: &[Modifier], r: &mut Script) -> Vec<BlockPos> {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let mut got = Vec::new();
    ok(FeaturePlacer::place_modifiers(
        &ctx,
        r,
        mods,
        BlockPos::new(0, 70, 0),
        &mut |_, p| {
            got.push(p);
            Ok(false)
        },
    ));
    got
}

#[test]
fn placer_processes_the_first_output_first_and_depth_first() {
    // the cuboid outputs (0,0),(0,1),(1,0),(1,1) (x outer, z inner); in_square then consumes two draws per position,
    // so the callback order shows which position was popped first
    let got = run_placer(
        &[cuboid_2x1x2(), Modifier::InSquare],
        &mut Script::digits16(&[1, 2, 3, 4, 5, 6, 7, 8]),
    );
    assert_eq!(
        got,
        vec![
            BlockPos::new(1, 70, 2),
            BlockPos::new(3, 70, 5),
            BlockPos::new(6, 70, 6),
            BlockPos::new(8, 70, 9),
        ]
    );
}

#[test]
fn placer_preserves_first_output_before_later_branch() {
    // A later branch must not overwrite the first branch's pending positions.
    // Count duplicates each cuboid output while preserving depth-first order.
    let got = run_placer(
        &[cuboid_2x1x2(), Modifier::Count(IntProv::Constant(2))],
        &mut Script::digits16(&[]),
    );
    assert_eq!(
        got.iter().map(|p| (p.x, p.z)).collect::<Vec<_>>(),
        vec![(0, 0), (0, 0), (0, 1), (0, 1), (1, 0), (1, 0), (1, 1), (1, 1)]
    );
}

#[test]
fn placer_runs_each_branch_to_the_end_before_the_next() {
    // three levels: cuboid (4 positions) -> offset +1 in x -> in_square; depth-first means the offset output of the
    // first position is squared immediately, drawing before the second position is even offset
    let off = Modifier::Offset {
        x: IntProv::Constant(1),
        y: IntProv::Constant(0),
        z: IntProv::Constant(0),
    };
    let got = run_placer(
        &[cuboid_2x1x2(), off, Modifier::InSquare],
        &mut Script::digits16(&[1, 2, 3, 4, 5, 6, 7, 8]),
    );
    assert_eq!(
        got,
        vec![
            BlockPos::new(2, 70, 2),
            BlockPos::new(4, 70, 5),
            BlockPos::new(7, 70, 6),
            BlockPos::new(9, 70, 9),
        ]
    );
}

#[test]
fn placer_with_no_modifiers_applies_the_origin_and_ors_without_short_circuit() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    let mut calls = 0;
    let placed = ok(FeaturePlacer::place_modifiers(
        &ctx,
        &mut rng(1),
        &[],
        BlockPos::new(1, 2, 3),
        &mut |_, p| {
            assert_eq!(p, BlockPos::new(1, 2, 3));
            calls += 1;
            Ok(true)
        },
    ));
    assert!(placed && calls == 1);
    let mut calls = 0;
    let placed = ok(FeaturePlacer::place_modifiers(
        &ctx,
        &mut Script::digits16(&[0, 0, 0, 0]),
        &[cuboid_2x1x2()],
        BlockPos::new(0, 70, 0),
        &mut |_, _| {
            calls += 1;
            Ok(calls == 1)
        },
    ));
    assert!(placed && calls == 4, "every output is applied even after a true result");
}

#[test]
fn placer_budget_exhaustion_declines_instead_of_truncating() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    // 4096 x 4096 outputs: the second count alone would need 16.7M pops
    let big = Modifier::Count(IntProv::Constant(4096));
    let r = FeaturePlacer::place_modifiers(
        &ctx,
        &mut rng(1),
        &[big.clone(), big],
        BlockPos::new(0, 70, 0),
        &mut |_, _| Ok(false),
    );
    assert!(matches!(r, Err(ExecError::Budget(_))), "{r:?}");
}

// ----------------------------------------------------------------------------------------------------------------
// predicates and survival
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn all_of_stops_at_the_first_false_child() {
    let e = env();
    let w = stone_world(e);
    let ctx = PlacementContext::new(e, &w, None);
    // at (31, 100, 0) the block is air: solid is false; the second child would read x = 47, outside the snapshot
    let far = Pred::MatchingBlockTag {
        off: [16, 0, 0],
        set: e.tag("minecraft:air").unwrap().clone(),
    };
    let all = Pred::AllOf(vec![Pred::Solid { off: [0; 3] }, far.clone()]);
    assert_eq!(all.test(&ctx, BlockPos::new(31, 100, 0)), Ok(false));
    let any = Pred::AnyOf(vec![Pred::Not(Box::new(Pred::Solid { off: [0; 3] })), far.clone()]);
    assert_eq!(any.test(&ctx, BlockPos::new(31, 100, 0)), Ok(true));
    // when reached, the failing read is an error, not a guess
    assert!(matches!(
        far.test(&ctx, BlockPos::new(31, 100, 0)),
        Err(ExecError::Outside(_))
    ));
}

#[test]
fn would_survive_follows_the_class_rules_and_the_support_tags() {
    let e = env();
    let sapling = SurviveState::compile(e, &s("minecraft:oak_sapling")).unwrap();
    let on = |ground: &str, st: &SurviveState| {
        let w = flat_world(e, ground, 62);
        let ctx = PlacementContext::new(e, &w, None);
        Pred::WouldSurvive {
            off: [0; 3],
            state: *st,
        }
        .test(&ctx, BlockPos::new(4, 63, 4))
    };
    assert_eq!(on("minecraft:grass_block", &sapling), Ok(true));
    assert_eq!(on("minecraft:dirt", &sapling), Ok(true));
    assert_eq!(on("minecraft:farmland", &sapling), Ok(true));
    assert_eq!(
        on("minecraft:stone", &sapling),
        Ok(false),
        "stone is not in supports_vegetation"
    );
    assert_eq!(on("minecraft:sand", &sapling), Ok(false));
    let cactus = SurviveState::compile(e, &s("minecraft:cactus")).unwrap();
    assert_eq!(on("minecraft:sand", &cactus), Ok(true));
    assert_eq!(on("minecraft:grass_block", &cactus), Ok(false));
    let propagule = SurviveState::compile(e, &s("minecraft:mangrove_propagule")).unwrap();
    assert_eq!(
        on("minecraft:clay", &propagule),
        Ok(true),
        "supports_mangrove_propagule adds clay"
    );
    assert_eq!(on("minecraft:stone", &propagule), Ok(false));
}

#[test]
fn would_survive_uses_double_plant_and_tall_seagrass_rules() {
    let e = env();
    let state = |name: &str, half: &str| map(&[("Name", s(name)), ("Properties", map(&[("half", s(half))]))]);
    let test = |w: &SnapshotWorld, value: Value, pos: BlockPos| {
        let ctx = PlacementContext::new(e, w, None);
        let state = SurviveState::compile(e, &value).unwrap();
        Pred::WouldSurvive { off: [0; 3], state }.test(&ctx, pos)
    };

    // DoublePlantBlock: LOWER delegates to VegetationBlock; UPPER requires its own LOWER half below.
    let mut w = flat_world(e, "minecraft:dirt", 62);
    assert_eq!(
        test(&w, state("minecraft:tall_grass", "lower"), BlockPos::new(4, 63, 4)),
        Ok(true)
    );
    w.set_state(
        BlockPos::new(4, 63, 4),
        state_with(e, "minecraft:tall_grass", &[("half", "upper")]),
    )
    .unwrap();
    assert_eq!(
        test(&w, state("minecraft:tall_grass", "upper"), BlockPos::new(4, 64, 4)),
        Ok(false)
    );
    w.set_state(
        BlockPos::new(4, 63, 4),
        state_with(e, "minecraft:tall_grass", &[("half", "lower")]),
    )
    .unwrap();
    assert_eq!(
        test(&w, state("minecraft:tall_grass", "upper"), BlockPos::new(4, 64, 4)),
        Ok(true)
    );

    // TallSeagrassBlock: LOWER also needs full source water at its own position; UPPER uses the pair rule.
    let mut w = flat_world(e, "minecraft:sand", 62);
    let lower = BlockPos::new(4, 63, 4);
    assert_eq!(test(&w, state("minecraft:tall_seagrass", "lower"), lower), Ok(false));
    w.set_state(lower, state_of(e, "minecraft:water")).unwrap();
    assert_eq!(test(&w, state("minecraft:tall_seagrass", "lower"), lower), Ok(true));
    w.set_state(lower, state_with(e, "minecraft:tall_seagrass", &[("half", "lower")]))
        .unwrap();
    assert_eq!(
        test(&w, state("minecraft:tall_seagrass", "upper"), lower.above()),
        Ok(true)
    );
}

#[test]
fn would_survive_sugar_cane_needs_water_next_to_its_support() {
    let e = env();
    let cane = SurviveState::compile(e, &s("minecraft:sugar_cane")).unwrap();
    let mut w = flat_world(e, "minecraft:sand", 62);
    let ctx_for = |w: &SnapshotWorld| {
        let ctx = PlacementContext::new(e, w, None);
        Pred::WouldSurvive {
            off: [0; 3],
            state: cane,
        }
        .test(&ctx, BlockPos::new(4, 63, 4))
    };
    assert_eq!(ctx_for(&w), Ok(false), "dry sand");
    w.set_state(BlockPos::new(5, 62, 4), state_of(e, "minecraft:water"))
        .unwrap();
    assert_eq!(ctx_for(&w), Ok(true), "water beside the sand block below");

    // diagonal water does not count, and water above the support row does not either
    let mut w = flat_world(e, "minecraft:sand", 62);
    w.set_state(BlockPos::new(5, 62, 5), state_of(e, "minecraft:water"))
        .unwrap();
    w.set_state(BlockPos::new(5, 63, 4), state_of(e, "minecraft:water"))
        .unwrap();
    assert_eq!(ctx_for(&w), Ok(false));
    // stacked on another cane
    let mut w = flat_world(e, "minecraft:stone", 62);
    w.set_state(BlockPos::new(4, 62, 4), state_of(e, "minecraft:sugar_cane"))
        .unwrap();
    assert_eq!(ctx_for(&w), Ok(true));
}

#[test]
fn would_survive_sugar_cane_accepts_only_adjacent_support_row_frosted_ice() {
    let e = env();
    let cane = SurviveState::compile(e, &s("minecraft:sugar_cane")).unwrap();
    let ice = state_of(e, "minecraft:frosted_ice");
    assert_eq!(
        e.states[usize::from(ice)].fluid,
        0,
        "exercise the block tag without fluid"
    );
    assert!(e
        .tag("minecraft:supports_sugar_cane_adjacently")
        .unwrap()
        .contains(e.states[usize::from(ice)].block));
    // SugarCaneBlock.canSurvive checks four horizontal neighbours of below(),
    // accepting either the fluid tag or the block tag at each position.
    for (neighbour, want) in [
        (BlockPos::new(5, 62, 4), true),
        (BlockPos::new(3, 62, 4), true),
        (BlockPos::new(4, 62, 5), true),
        (BlockPos::new(4, 62, 3), true),
        (BlockPos::new(5, 62, 5), false),
        (BlockPos::new(5, 63, 4), false),
    ] {
        let mut w = flat_world(e, "minecraft:sand", 62);
        w.set_state(neighbour, ice).unwrap();
        let ctx = PlacementContext::new(e, &w, None);
        let pred = Pred::WouldSurvive {
            off: [0; 3],
            state: cane,
        };
        assert_eq!(pred.test(&ctx, BlockPos::new(4, 63, 4)), Ok(want), "{neighbour:?}");
    }
}

#[test]
fn would_survive_cactus_rejects_solid_or_lava_neighbours_and_liquid_above() {
    let e = env();
    let cactus = SurviveState::compile(e, &s("minecraft:cactus")).unwrap();
    let test = |w: &SnapshotWorld| {
        let ctx = PlacementContext::new(e, w, None);
        Pred::WouldSurvive {
            off: [0; 3],
            state: cactus,
        }
        .test(&ctx, BlockPos::new(4, 63, 4))
    };
    let mut w = flat_world(e, "minecraft:sand", 62);
    assert_eq!(test(&w), Ok(true));
    w.set_state(BlockPos::new(3, 63, 4), state_of(e, "minecraft:stone"))
        .unwrap();
    assert_eq!(test(&w), Ok(false), "solid west neighbour");
    let mut w = flat_world(e, "minecraft:sand", 62);
    w.set_state(BlockPos::new(4, 63, 5), state_of(e, "minecraft:lava"))
        .unwrap();
    assert_eq!(test(&w), Ok(false), "lava neighbour");
    let mut w = flat_world(e, "minecraft:sand", 62);
    w.set_state(BlockPos::new(4, 64, 4), state_of(e, "minecraft:water"))
        .unwrap();
    assert_eq!(test(&w), Ok(false), "liquid above");
}

#[test]
fn state_predicates_agree_with_the_baked_flags_over_every_block_state() {
    let e = env();
    let mut w = stone_world(e);
    let air_tag = e.tag("minecraft:air").unwrap().clone();
    let logs = e.tag("minecraft:logs").unwrap().clone();
    let water = e
        .fluid_set(&Value::List(vec![s("minecraft:water"), s("minecraft:flowing_water")]))
        .unwrap();
    let pos = BlockPos::new(0, 100, 0);
    let mut n = 0;
    for (id, info) in e.states.iter().enumerate() {
        w.set_state(pos, id as u16).unwrap();
        let ctx = PlacementContext::new(e, &w, None);
        let t = |p: Pred| p.test(&ctx, pos).unwrap();
        assert_eq!(t(Pred::Solid { off: [0; 3] }), info.solid());
        assert_eq!(t(Pred::Replaceable { off: [0; 3] }), info.replaceable());
        assert_eq!(
            t(Pred::MatchingBlockTag {
                off: [0; 3],
                set: air_tag.clone()
            }),
            air_tag.contains(info.block)
        );
        assert_eq!(
            t(Pred::MatchingBlockTag {
                off: [0; 3],
                set: logs.clone()
            }),
            logs.contains(info.block)
        );
        assert_eq!(
            t(Pred::MatchingFluids {
                off: [0; 3],
                set: water
            }),
            info.fluid != 0 && water.contains(info.fluid)
        );
        for face in crate::features::dir::Direction::ALL {
            assert_eq!(
                t(Pred::HasSturdyFace { off: [0; 3], face }),
                info.sturdy & (1 << (face as u32 * 3)) != 0
            );
        }
        // offsets read the neighbour, not the origin
        let probe = BlockPos::new(0, 99, 0);
        assert_eq!(
            Pred::Solid { off: [0, 1, 0] }.test(&ctx, probe).unwrap(),
            info.solid(),
            "offset +y from the block below reads the state under test"
        );
        n += 1;
    }
    assert_eq!(n, e.states.len());
}

#[test]
fn matching_blocks_and_fluids_compile_from_the_data_shapes() {
    let e = env();
    let a = Pred::compile(
        e,
        &map(&[
            ("type", s("minecraft:matching_blocks")),
            ("blocks", s("minecraft:water")),
            ("offset", Value::List(vec![Value::I32(0), Value::I32(1), Value::I32(0)])),
        ]),
    )
    .unwrap();
    let b = Pred::compile(
        e,
        &map(&[
            ("type", s("minecraft:matching_blocks")),
            ("blocks", Value::List(vec![s("minecraft:water"), s("minecraft:lava")])),
        ]),
    )
    .unwrap();
    let c = Pred::compile(
        e,
        &map(&[
            ("type", s("minecraft:matching_blocks")),
            ("blocks", s("#minecraft:corals")),
        ]),
    )
    .unwrap();
    let mut w = stone_world(e);
    w.set_state(BlockPos::new(0, 101, 0), state_of(e, "minecraft:water"))
        .unwrap();
    w.set_state(BlockPos::new(2, 100, 0), state_of(e, "minecraft:lava"))
        .unwrap();
    w.set_state(BlockPos::new(4, 100, 0), state_of(e, "minecraft:tube_coral"))
        .unwrap();
    let ctx = PlacementContext::new(e, &w, None);
    assert_eq!(a.test(&ctx, BlockPos::new(0, 100, 0)), Ok(true));
    assert_eq!(a.test(&ctx, BlockPos::new(0, 101, 0)), Ok(false));
    assert_eq!(b.test(&ctx, BlockPos::new(2, 100, 0)), Ok(true));
    assert_eq!(c.test(&ctx, BlockPos::new(4, 100, 0)), Ok(true));
    assert_eq!(c.test(&ctx, BlockPos::new(2, 100, 0)), Ok(false));
    for bad in [
        map(&[
            ("type", s("minecraft:matching_blocks")),
            ("blocks", s("minecraft:no_such_block")),
        ]),
        map(&[
            ("type", s("minecraft:matching_block_tag")),
            ("tag", s("minecraft:not_baked")),
        ]),
        map(&[
            ("type", s("minecraft:matching_block_tag")),
            ("tag", s("#minecraft:air")),
        ]),
        map(&[("type", s("minecraft:unobstructed"))]),
        map(&[
            ("type", s("minecraft:solid")),
            (
                "offset",
                Value::List(vec![Value::I32(17), Value::I32(0), Value::I32(0)]),
            ),
        ]),
    ] {
        assert!(Pred::compile(e, &bad).is_err(), "{bad:?}");
    }
}

// ----------------------------------------------------------------------------------------------------------------
// the world view
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn stored_heightmaps_are_returned_as_they_are_and_absent_ones_are_primed_from_the_blocks() {
    let e = env();
    let mut w = flat_world(e, "minecraft:stone", 62);
    // flat_world stores all six maps; replace one and remove another by building a world with none
    w.set_heightmap(4, HM_WORLD_SURFACE_WG, vec![100; 256]).unwrap();
    assert_eq!(
        w.heightmap(HM_WORLD_SURFACE_WG, 3, 3),
        Ok(100),
        "stale stored map is not recomputed"
    );
    let mut bare = SnapshotWorld::filled(e, (0, 0), (-64, 384, 63), e.air, 0, 1).unwrap();
    for x in -16..32 {
        for z in -16..32 {
            for y in -64..=62 {
                bare.set_state(BlockPos::new(x, y, z), state_of(e, "minecraft:stone"))
                    .unwrap();
            }
        }
    }
    // water over stone: OCEAN_FLOOR sees the stone, WORLD_SURFACE and MOTION_BLOCKING see the water
    for x in 0..16 {
        for z in 0..16 {
            for y in 63..=65 {
                bare.set_state(BlockPos::new(x, y, z), state_of(e, "minecraft:water"))
                    .unwrap();
            }
        }
    }
    assert!(!bare.has_stored_heightmap(4, HM_OCEAN_FLOOR));
    assert_eq!(bare.heightmap(HM_OCEAN_FLOOR, 5, 5), Ok(63));
    assert_eq!(bare.heightmap(HM_WORLD_SURFACE, 5, 5), Ok(66));
    assert_eq!(bare.heightmap(HM_MOTION_BLOCKING, 5, 5), Ok(66));
    assert_eq!(bare.heightmap(HM_OCEAN_FLOOR, -5, -5), Ok(63));
    assert!(bare.heightmap(6, 0, 0).is_err());
    assert!(matches!(
        bare.heightmap(HM_OCEAN_FLOOR, 32, 0),
        Err(ExecError::Outside(_))
    ));
}

#[test]
fn out_of_range_y_reads_void_air_and_sections_of_cave_air_read_plain_air() {
    let e = env();
    let w = stone_world(e);
    assert_eq!(w.state_id(BlockPos::new(0, -65, 0)), Ok(e.void_air));
    assert_eq!(w.state_id(BlockPos::new(0, 320, 0)), Ok(e.void_air));
    assert_eq!(w.state_id(BlockPos::new(0, 319, 0)), Ok(e.air));
}

fn _unused(_: Res<()>) {}
