//! `OreFeature` and `ScatteredOreFeature`: ore veins as ellipsoid blobs along a random segment, and scattered single
//! blocks around the origin. Both share `AbstractOreFeature.canPlaceOre` (target rule test, the air-exposure discard).
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.AbstractOreFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.OreFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.ScatteredOreFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.BlockReplacement
// mirror-of: net.minecraft.world.level.chunk.BulkSectionAccess
//!
//! `OreFeature` writes through `BulkSectionAccess` straight into the sections (no heightmap, block entity or mark),
//! reads the raw section voxels (a cave-air voxel of an otherwise empty section is still cave air) and checks
//! `ensureCanWrite` per voxel; `ScatteredOreFeature` goes through `WorldGenLevel.getBlockState/setBlock(…, 2)`.

use super::cfg::{cfg, Cfg};
use super::env::{ExecEnv, StateId};
use super::feature::FeatureCtx;
use super::providers::next_bounded;
use super::rule::RuleTest;
use super::world::WorldView;
use super::{ExecError, Res, HM_OCEAN_FLOOR_WG};
use crate::features::dir::Direction;
use crate::features::hostmath::Math;
use crate::features::mth;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::value::Value;

/// `3.1415927f`, the float constant of the bytecode (the f32 nearest to pi).
const PI_F32: f32 = core::f32::consts::PI;

#[derive(Clone, Debug)]
pub struct OreTarget {
    pub rule: RuleTest,
    pub state: StateId,
}

#[derive(Clone, Debug)]
pub struct OreCfg {
    pub targets: Vec<OreTarget>,
    pub size: i32,
    pub discard: f32,
}

impl OreCfg {
    /// `AbstractOreFeature.makeCodec`: `targets` (list of `{target, state}`), `size` in 0..=64 and
    /// `discard_chance_on_air_exposure` in 0.0..=1.0 (all three required).
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        let size = c.i32("size")?;
        if !(0..=64).contains(&size) {
            return Err(ExecError::Config("ore size must be in 0..=64".into()));
        }
        let discard = c.f32("discard_chance_on_air_exposure")?;
        if !(0.0..=1.0).contains(&discard) {
            return Err(ExecError::Config(
                "discard_chance_on_air_exposure must be in 0..=1".into(),
            ));
        }
        let Value::List(items) = c.req("targets")? else {
            return Err(ExecError::Config("ore targets must be a list".into()));
        };
        let mut targets = Vec::with_capacity(items.len());
        for item in items {
            let t = cfg(item, "ore target")?;
            targets.push(OreTarget {
                rule: RuleTest::compile(env, t.req("target")?)?,
                state: env.state_from_value(t.req("state")?)?,
            });
        }
        Ok(Self { targets, size, discard })
    }

    /// `AbstractOreFeature.shouldSkipAirCheck(random, discardChance)`: no draw for chances `<= 0` and `>= 1`.
    fn skip_air_check(&self, rng: &mut impl BitRandom) -> bool {
        let chance = self.discard;
        if chance <= 0.0 {
            return true;
        }
        if chance >= 1.0 {
            return false;
        }
        // vanilla: `random.nextFloat() >= chance` skips the check
        let check_applies = rng.next_float() < chance;
        if mutant("ore-discard-inverted") {
            check_applies
        } else {
            !check_applies
        }
    }

    /// `AbstractOreFeature.canPlaceOre(state, getter, random, target, pos)`.
    fn can_place(
        &self,
        ctx: &FeatureCtx<'_>,
        state: StateId,
        rng: &mut impl BitRandom,
        target: &OreTarget,
        pos: BlockPos,
        getter: &dyn Fn(BlockPos) -> Res<StateId>,
    ) -> Res<bool> {
        if !target.rule.test(ctx.env.state(state)?, pos) {
            return Ok(false);
        }
        if mutant("ore-air-exposure-ignored") || self.skip_air_check(rng) {
            return Ok(true);
        }
        Ok(!is_adjacent_to_air(ctx.env, getter, pos)?)
    }
}

/// `AbstractOreFeature.isAdjacentToAir`: any of the six neighbours (in `Direction.values()` order) is air.
fn is_adjacent_to_air(env: &ExecEnv, getter: &dyn Fn(BlockPos) -> Res<StateId>, pos: BlockPos) -> Res<bool> {
    for d in Direction::values() {
        if env.state(getter(pos.relative(*d))?)?.is_air() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A growable bit set (`java.util.BitSet`): reading beyond the end is `false`, setting grows it.
#[derive(Default)]
struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    fn get(&self, i: usize) -> bool {
        self.words.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
    }
    fn set(&mut self, i: usize) {
        if self.words.len() <= i / 64 {
            self.words.resize(i / 64 + 1, 0);
        }
        self.words[i / 64] |= 1 << (i % 64);
    }
}

/// A loop coordinate that would pass `i32::MAX` (vanilla would wrap; no window position gets there).
pub(super) fn coordinate_overflow() -> ExecError {
    ExecError::Bound("coordinate overflow".into())
}

/// `OreFeature.place(level, generator, random, origin)`.
pub fn place_ore(cfg: &OreCfg, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
    let f = rng.next_float() * PI_F32;
    let g = cfg.size as f32 / 8.0f32;
    let i = mth::ceil_f32((cfg.size as f32 / 16.0f32 * 2.0f32 + 1.0f32) / 2.0f32);
    let sin = Math::sin(f64::from(f));
    let cos = Math::cos(f64::from(f));
    let gd = f64::from(g);
    let x1 = f64::from(origin.x) + sin * gd;
    let x2 = f64::from(origin.x) - sin * gd;
    let z1 = f64::from(origin.z) + cos * gd;
    let z2 = f64::from(origin.z) - cos * gd;
    let lift = if mutant("ore-y-offset-one") { 1 } else { 2 };
    let y1 = f64::from(origin.y.wrapping_add(next_bounded(rng, 3)?).wrapping_sub(lift));
    let y2 = f64::from(origin.y.wrapping_add(next_bounded(rng, 3)?).wrapping_sub(lift));
    let cg = mth::ceil_f32(g);
    let n = origin.x.wrapping_sub(cg).wrapping_sub(i);
    let o = origin.y.wrapping_sub(2).wrapping_sub(i);
    let p = origin.z.wrapping_sub(cg).wrapping_sub(i);
    let q = 2i32.wrapping_mul(cg.wrapping_add(i));
    let r = 2i32.wrapping_mul(2i32.wrapping_add(i));
    let mut s = n;
    while i64::from(s) <= i64::from(n) + i64::from(q) {
        let mut t = p;
        while i64::from(t) <= i64::from(p) + i64::from(q) {
            let top = if mutant("ore-height-map-type") {
                ctx.pctx.height(super::HM_OCEAN_FLOOR, s, t)?
            } else {
                ctx.pctx.height(HM_OCEAN_FLOOR_WG, s, t)?
            };
            if o <= top {
                return do_place(cfg, ctx, rng, [x1, x2, z1, z2, y1, y2], [n, o, p, q, r]);
            }
            t = t.checked_add(1).ok_or_else(coordinate_overflow)?;
        }
        s = s.checked_add(1).ok_or_else(coordinate_overflow)?;
    }
    Ok(false)
}

/// `OreFeature.doPlace`: the spheres along the segment, the merge of overlapping spheres, and the voxel loop.
fn do_place(
    cfg: &OreCfg,
    ctx: &FeatureCtx<'_>,
    rng: &mut impl BitRandom,
    [x1, x2, z1, z2, y1, y2]: [f64; 6],
    [n, o, p, q, r]: [i32; 5],
) -> Res<bool> {
    let size = cfg.size as usize;
    let mut placed = 0i32;
    let mut seen = BitSet::default();
    let mut blob = vec![0f64; size * 4];
    for i in 0..size {
        let t = i as f32 / cfg.size as f32;
        let td = f64::from(t);
        let cx = mth::lerp(td, x1, x2);
        let cy = mth::lerp(td, y1, y2);
        let cz = mth::lerp(td, z1, z2);
        let d = rng.next_double() * f64::from(cfg.size) / 16.0;
        let h = (f64::from(mth::sin(f64::from(PI_F32 * t)) + 1.0f32) * d + 1.0) / 2.0;
        blob[i * 4] = cx;
        blob[i * 4 + 1] = cy;
        blob[i * 4 + 2] = cz;
        blob[i * 4 + 3] = h;
    }
    for i in 0..size.saturating_sub(1) {
        if blob[i * 4 + 3] <= 0.0 {
            continue;
        }
        for j in i + 1..size {
            if blob[j * 4 + 3] <= 0.0 {
                continue;
            }
            let dx = blob[i * 4] - blob[j * 4];
            let dy = blob[i * 4 + 1] - blob[j * 4 + 1];
            let dz = blob[i * 4 + 2] - blob[j * 4 + 2];
            let dr = blob[i * 4 + 3] - blob[j * 4 + 3];
            if dr * dr > dx * dx + dy * dy + dz * dz {
                if (dr > 0.0) != mutant("ore-overlap-keeps-the-larger-sphere") {
                    blob[j * 4 + 3] = -1.0;
                } else {
                    blob[i * 4 + 3] = -1.0;
                }
            }
        }
    }
    let world = ctx.world;
    let raw = |pos: BlockPos| world.section_state(pos);
    for i in 0..size {
        let radius = blob[i * 4 + 3];
        if radius < 0.0 {
            continue;
        }
        let (cx, cy, cz) = (blob[i * 4], blob[i * 4 + 1], blob[i * 4 + 2]);
        let min_x = mth::floor(cx - radius).max(n);
        let min_y = mth::floor(cy - radius).max(o);
        let min_z = mth::floor(cz - radius).max(p);
        let max_x = mth::floor(cx + radius).max(min_x);
        let max_y = mth::floor(cy + radius).max(min_y);
        let max_z = mth::floor(cz + radius).max(min_z);
        let mut x = min_x;
        while x <= max_x {
            let dx = (f64::from(x) + 0.5 - cx) / radius;
            if dx * dx < 1.0 {
                let mut y = min_y;
                while y <= max_y {
                    let dy = (f64::from(y) + 0.5 - cy) / radius;
                    if dx * dx + dy * dy < 1.0 {
                        let mut z = min_z;
                        while z <= max_z {
                            let dz = (f64::from(z) + 0.5 - cz) / radius;
                            if dx * dx + dy * dy + dz * dz < 1.0 && !ctx.pctx.is_outside_build_height(y) {
                                let at = (x.wrapping_sub(n))
                                    .wrapping_add(y.wrapping_sub(o).wrapping_mul(q))
                                    .wrapping_add(z.wrapping_sub(p).wrapping_mul(q).wrapping_mul(r));
                                let idx = usize::try_from(at)
                                    .map_err(|_| ExecError::Bound("ore bit set index below zero".into()))?;
                                if !seen.get(idx) || mutant("ore-bitset-ignored") {
                                    seen.set(idx);
                                    let pos = BlockPos::new(x, y, z);
                                    if world.can_write(pos) {
                                        let state = world.section_state(pos)?;
                                        for target in &cfg.targets {
                                            if cfg.can_place(ctx, state, rng, target, pos, &raw)? {
                                                ctx.set_section(&*rng, pos, target.state)?;
                                                placed += 1;
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            z = z.checked_add(1).ok_or_else(coordinate_overflow)?;
                        }
                    }
                    y = y.checked_add(1).ok_or_else(coordinate_overflow)?;
                }
            }
            x = x.checked_add(1).ok_or_else(coordinate_overflow)?;
        }
    }
    Ok(placed > 0)
}

/// `Math.round(float)`: `floor(x + 0.5)` evaluated exactly, saturating to the int range, NaN is 0.
fn java_round(x: f32) -> i32 {
    (f64::from(x) + 0.5).floor() as i32
}

/// `ScatteredOreFeature.getRandomPlacementInOneAxisRelativeToOrigin`.
fn axis_offset(rng: &mut impl BitRandom, spread: i32) -> i32 {
    let a = rng.next_float();
    let b = rng.next_float();
    java_round((a - b) * spread as f32)
}

/// `ScatteredOreFeature.place`: `nextInt(size + 1)` attempts, each at a random offset around the origin whose spread
/// grows with the attempt number up to 7; always reports success.
pub fn place_scattered_ore(
    cfg: &OreCfg,
    ctx: &FeatureCtx<'_>,
    rng: &mut impl BitRandom,
    origin: BlockPos,
) -> Res<bool> {
    let attempts = next_bounded(rng, cfg.size.wrapping_add(1))?;
    let getter = |pos: BlockPos| ctx.world.state_id(pos);
    for i in 0..attempts {
        let spread = i.min(7);
        let dx = axis_offset(rng, spread);
        let dy = axis_offset(rng, spread);
        let dz = axis_offset(rng, spread);
        let pos = origin.offset(dx, dy, dz);
        let state = ctx.world.state_id(pos)?;
        for target in &cfg.targets {
            if cfg.can_place(ctx, state, rng, target, pos, &getter)? {
                ctx.set_block(&*rng, pos, target.state, 2)?;
                break;
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::*;
    use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
    use crate::features::exec::testing::{env, flat_world, state_of};
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::world::{SnapshotWorld, WorldView};
    use crate::features::random::WorldgenRandom;
    use gaius_noise::random::RandomKind;

    fn map(fields: &[(&str, Value)]) -> Value {
        let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(f)
    }

    fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    /// `{type: ore, size, discard_chance_on_air_exposure, targets: [{target: base_stone_overworld, state: coal_ore}, ...]}`
    fn ore_value(kind: &str, size: i32, discard: f32, states: &[&str]) -> Value {
        let targets = states
            .iter()
            .map(|st| {
                map(&[
                    (
                        "target",
                        map(&[
                            ("predicate_type", s("minecraft:tag_match")),
                            ("tag", s("minecraft:base_stone_overworld")),
                        ]),
                    ),
                    ("state", s(st)),
                ])
            })
            .collect();
        map(&[
            ("type", s(kind)),
            ("size", Value::I32(size)),
            ("discard_chance_on_air_exposure", Value::F32(discard)),
            ("targets", Value::List(targets)),
        ])
    }

    fn compile(kind: &str, size: i32, discard: f32, states: &[&str]) -> Implemented {
        match FeatureSlot::compile(env(), &ore_value(kind, size, discard, states)) {
            FeatureSlot::Implemented(f) => f,
            other => panic!("{other:?}"),
        }
    }

    fn ore_cfg(f: &Implemented) -> &OreCfg {
        match f {
            Implemented::Ore(c) | Implemented::ScatteredOre(c) => c,
            other => panic!("{other:?}"),
        }
    }

    /// Stone ground up to y = 63 with a deterministic scatter of air pockets (caves) so that the air-exposure check matters.
    fn cave_world() -> SnapshotWorld {
        let e = env();
        let mut w = flat_world(e, "minecraft:stone", 63);
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..2500 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let (px, py, pz) = (
                (x % 48) as i32 - 16,
                ((x >> 8) % 120) as i32 - 56,
                ((x >> 20) % 48) as i32 - 16,
            );
            w.set_state(BlockPos::new(px, py, pz), e.air).unwrap();
        }
        w
    }

    /// A literal, independent transcription of `OreFeature.place/doPlace` (HashMap overlay, `i64` indices, `HashSet` as
    /// the bit set): the model the optimised implementation must equal for every seed.
    fn reference(
        w: &SnapshotWorld,
        cfg: &OreCfg,
        rng: &mut WorldgenRandom,
        origin: BlockPos,
        out: &mut HashMap<BlockPos, StateId>,
    ) -> bool {
        let e = env();
        let size = i64::from(cfg.size);
        let f = rng.next_float() * core::f32::consts::PI;
        let g = cfg.size as f32 / 8.0;
        let i = (((cfg.size as f32 / 16.0) * 2.0 + 1.0) / 2.0).ceil() as i32;
        let (sn, cs) = (Math::sin(f64::from(f)), Math::cos(f64::from(f)));
        let (d, ee) = (
            f64::from(origin.x) + sn * f64::from(g),
            f64::from(origin.x) - sn * f64::from(g),
        );
        let (h, j) = (
            f64::from(origin.z) + cs * f64::from(g),
            f64::from(origin.z) - cs * f64::from(g),
        );
        let l = f64::from(origin.y + rng.next_int_bound(3) - 2);
        let m = f64::from(origin.y + rng.next_int_bound(3) - 2);
        let gc = g.ceil() as i32;
        let (n, o, p) = (origin.x - gc - i, origin.y - 2 - i, origin.z - gc - i);
        let (q, r) = (2 * (gc + i), 2 * (2 + i));
        let mut start = None;
        'search: for sx in n..=n + q {
            for sz in p..=p + q {
                if o <= w.heightmap(2, sx, sz).unwrap() {
                    start = Some(());
                    break 'search;
                }
            }
        }
        if start.is_none() {
            return false;
        }
        let mut blob: Vec<[f64; 4]> = Vec::new();
        for k in 0..size {
            let t = k as f32 / cfg.size as f32;
            let td = f64::from(t);
            let x = d + td * (ee - d);
            let y = l + td * (m - l);
            let z = h + td * (j - h);
            let dd = rng.next_double() * f64::from(cfg.size) / 16.0;
            let rad = (f64::from(mth::sin(f64::from(core::f32::consts::PI * t)) + 1.0) * dd + 1.0) / 2.0;
            blob.push([x, y, z, rad]);
        }
        for a in 0..blob.len().saturating_sub(1) {
            if blob[a][3] <= 0.0 {
                continue;
            }
            for b in a + 1..blob.len() {
                if blob[b][3] <= 0.0 {
                    continue;
                }
                let (dx, dy, dz) = (
                    blob[a][0] - blob[b][0],
                    blob[a][1] - blob[b][1],
                    blob[a][2] - blob[b][2],
                );
                let dr = blob[a][3] - blob[b][3];
                if dr * dr > dx * dx + dy * dy + dz * dz {
                    if dr > 0.0 {
                        blob[b][3] = -1.0;
                    } else {
                        blob[a][3] = -1.0;
                    }
                }
            }
        }
        let mut seen: HashSet<i64> = HashSet::new();
        let read = |out: &HashMap<BlockPos, StateId>, pos: BlockPos| -> StateId {
            out.get(&pos).copied().unwrap_or_else(|| w.section_state(pos).unwrap())
        };
        let mut placed = 0;
        for &[cx, cy, cz, rad] in &blob {
            if rad < 0.0 {
                continue;
            }
            let lo_x = ((cx - rad).floor() as i32).max(n);
            let lo_y = ((cy - rad).floor() as i32).max(o);
            let lo_z = ((cz - rad).floor() as i32).max(p);
            let hi_x = ((cx + rad).floor() as i32).max(lo_x);
            let hi_y = ((cy + rad).floor() as i32).max(lo_y);
            let hi_z = ((cz + rad).floor() as i32).max(lo_z);
            for x in lo_x..=hi_x {
                let dx = (f64::from(x) + 0.5 - cx) / rad;
                if dx * dx >= 1.0 {
                    continue;
                }
                for y in lo_y..=hi_y {
                    let dy = (f64::from(y) + 0.5 - cy) / rad;
                    if dx * dx + dy * dy >= 1.0 {
                        continue;
                    }
                    for z in lo_z..=hi_z {
                        let dz = (f64::from(z) + 0.5 - cz) / rad;
                        if dx * dx + dy * dy + dz * dz >= 1.0 || !(-64..320).contains(&y) {
                            continue;
                        }
                        let key = i64::from(x - n)
                            + i64::from(y - o) * i64::from(q)
                            + i64::from(z - p) * i64::from(q) * i64::from(r);
                        if !seen.insert(key) {
                            continue;
                        }
                        let pos = BlockPos::new(x, y, z);
                        let state = read(out, pos);
                        for t in &cfg.targets {
                            if !t.rule.test(e.state(state).unwrap(), pos) {
                                continue;
                            }
                            let skip = if cfg.discard <= 0.0 {
                                true
                            } else if cfg.discard >= 1.0 {
                                false
                            } else {
                                rng.next_float() >= cfg.discard
                            };
                            let ok = skip
                                || !Direction::ALL
                                    .iter()
                                    .any(|dir| e.state(read(out, pos.relative(*dir))).unwrap().is_air());
                            if ok {
                                out.insert(pos, t.state);
                                placed += 1;
                                break;
                            }
                        }
                    }
                }
            }
        }
        placed > 0
    }

    fn run_both(
        cfg: &Implemented,
        seed: i64,
        origin: BlockPos,
    ) -> (
        bool,
        bool,
        HashMap<BlockPos, StateId>,
        HashMap<BlockPos, StateId>,
        u64,
        u64,
    ) {
        let (wa, wb) = (cave_world(), cave_world());
        let mut ra = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        let mut rb = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        let mut want = HashMap::new();
        let ref_result = reference(&wa, ore_cfg(cfg), &mut ra, origin, &mut want);
        let ctx = FeatureCtx::new(env(), &wb, None);
        let got_result = cfg.place(&ctx, &mut rb, origin).unwrap();
        // what the kernel changed: every voxel of the window that differs from a fresh world
        let fresh = cave_world();
        let mut got = HashMap::new();
        for x in -16..32 {
            for z in -16..32 {
                for y in -64..320 {
                    let pos = BlockPos::new(x, y, z);
                    let a = wb.section_state(pos).unwrap();
                    if a != fresh.section_state(pos).unwrap() {
                        got.insert(pos, a);
                    }
                }
            }
        }
        // the reference only records a write when the state differs
        want.retain(|pos, st| fresh.section_state(*pos).unwrap() != *st);
        (
            ref_result,
            got_result,
            want,
            got,
            ra.next_long() as u64,
            rb.next_long() as u64,
        )
    }

    #[test]
    fn ore_matches_a_literal_reference_model_for_every_seed_and_discard_chance() {
        let mut changed_total = 0usize;
        for (size, discard) in [(17, 0.0f32), (9, 0.5), (33, 1.0), (64, 0.25), (3, 0.9), (20, 0.5)] {
            let cfg = compile(
                "minecraft:ore",
                size,
                discard,
                &["minecraft:coal_ore", "minecraft:deepslate_coal_ore"],
            );
            // fewer seeds when every mutation hook reads its environment variable (the mutation loop)
            for seed in 0..if cfg!(feature = "mutate") { 24i64 } else { 60 } {
                let origin = BlockPos::new(
                    4 + (seed % 7) as i32,
                    -30 + (seed * 3 % 80) as i32,
                    5 + (seed % 5) as i32,
                );
                let (a, b, want, got, next_a, next_b) = run_both(&cfg, seed, origin);
                assert_eq!(
                    (a, &want, next_a),
                    (b, &got, next_b),
                    "size {size} discard {discard} seed {seed}"
                );
                changed_total += got.len();
            }
        }
        assert!(
            changed_total > 3000,
            "the property test must actually place ore ({changed_total} voxels)"
        );
    }

    #[test]
    fn ore_size_zero_draws_the_header_only_and_places_nothing() {
        let w = flat_world(env(), "minecraft:stone", 63);
        let cfg = compile("minecraft:ore", 0, 0.0, &["minecraft:coal_ore"]);
        let mut rng = ScriptedRandom::new(&[0, 1, 1]);
        let ctx = FeatureCtx::new(env(), &w, None);
        assert!(!cfg.place(&ctx, &mut rng, BlockPos::new(4, 30, 4)).unwrap());
        assert_eq!(rng.draws, 3, "nextFloat and two nextInt(3)");
        assert_eq!(rng.remaining(), 0);
    }

    #[test]
    fn ore_config_ranges_follow_the_codec() {
        let e = env();
        for (size, discard) in [(65, 0.0f32), (-1, 0.0), (5, 1.5), (5, -0.1)] {
            let slot = FeatureSlot::compile(e, &ore_value("minecraft:ore", size, discard, &["minecraft:coal_ore"]));
            assert!(
                matches!(slot, FeatureSlot::Broken(ExecError::Config(_))),
                "size {size} discard {discard}: {slot:?}"
            );
        }
        assert!(matches!(
            FeatureSlot::compile(e, &ore_value("minecraft:ore", 64, 1.0, &["minecraft:coal_ore"])),
            FeatureSlot::Implemented(_)
        ));
    }

    /// A tight world: one air voxel next to the blob centre decides the exposure rule.
    #[test]
    fn air_exposure_discard_applies_the_neighbour_check_with_the_configured_chance() {
        let e = env();
        let target = OreTarget {
            rule: RuleTest::compile(
                e,
                &map(&[
                    ("predicate_type", s("minecraft:tag_match")),
                    ("tag", s("minecraft:base_stone_overworld")),
                ]),
            )
            .unwrap(),
            state: state_of(e, "minecraft:coal_ore"),
        };
        let mut w = flat_world(e, "minecraft:stone", 63);
        w.set_state(BlockPos::new(5, 40, 4), e.air).unwrap(); // east neighbour of (4,40,4): exposed
        let ctx = FeatureCtx::new(e, &w, None);
        let getter = |pos: BlockPos| w.section_state(pos);
        let pos = BlockPos::new(4, 40, 4);
        let stone = state_of(e, "minecraft:stone");
        let cfg = |discard: f32| OreCfg {
            targets: vec![target.clone()],
            size: 1,
            discard,
        };
        // chance 0: never checks, no draw; chance 1: always checks, no draw
        let mut none = ScriptedRandom::new(&[]);
        assert!(cfg(0.0)
            .can_place(&ctx, stone, &mut none, &target, pos, &getter)
            .unwrap());
        assert!(!cfg(1.0)
            .can_place(&ctx, stone, &mut none, &target, pos, &getter)
            .unwrap());
        // chance 0.5: the check applies when nextFloat() < 0.5 (raw 24 bit value below 2^23)
        let mut below = ScriptedRandom::new(&[(1 << 23) - 1]);
        assert!(
            !cfg(0.5)
                .can_place(&ctx, stone, &mut below, &target, pos, &getter)
                .unwrap(),
            "float just below the chance: exposed block is rejected"
        );
        let mut above = ScriptedRandom::new(&[1 << 23]);
        assert!(
            cfg(0.5)
                .can_place(&ctx, stone, &mut above, &target, pos, &getter)
                .unwrap(),
            "float equal to the chance: the check is skipped"
        );
        // a block that is not exposed passes either way, and a rule failure draws nothing
        let inner = BlockPos::new(10, 20, 10);
        let mut below = ScriptedRandom::new(&[0]);
        assert!(cfg(0.5)
            .can_place(&ctx, stone, &mut below, &target, inner, &getter)
            .unwrap());
        let dirt = state_of(e, "minecraft:dirt");
        let mut none = ScriptedRandom::new(&[]);
        assert!(!cfg(0.5)
            .can_place(&ctx, dirt, &mut none, &target, inner, &getter)
            .unwrap());
        assert_eq!(none.draws, 0);
    }

    #[test]
    fn ore_visits_each_voxel_once() {
        // with a 0.5 chance every first visit of a rule-passing voxel draws one float; revisits would draw again
        let cfg = compile("minecraft:ore", 64, 0.5, &["minecraft:coal_ore"]);
        let w = flat_world(env(), "minecraft:stone", 63);
        let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 11);
        let ctx = FeatureCtx::new(env(), &w, None);
        let mut traced = crate::features::exec::rng::TracedRandom::new(&mut rng, false);
        assert!(cfg.place(&ctx, &mut traced, BlockPos::new(4, 20, 4)).unwrap());
        // header: 1 float + 2 ints; blob: 64 doubles of 2 draws each; then at most one float per distinct stone voxel
        let blob_draws = 3 + 64 * 2;
        let covered = (0..48)
            .flat_map(|x| (0..48).flat_map(move |z| (-64..64).map(move |y| (x - 16, y, z - 16))))
            .filter(|&(x, y, z)| {
                w.section_state(BlockPos::new(x, y, z)).unwrap() != state_of(env(), "minecraft:stone")
            });
        let placed = covered.count() as u64;
        assert!(traced.draws.draws >= blob_draws);
        assert!(
            traced.draws.draws - blob_draws >= placed,
            "every placed block drew its float"
        );
        assert!(
            traced.draws.draws - blob_draws <= 2600,
            "bounded by the blob volume, not by repeated visits"
        );
    }

    #[test]
    fn ore_writes_only_through_the_section_path() {
        let e = env();
        let w = flat_world(e, "minecraft:stone", 63);
        let cfg = compile("minecraft:ore", 40, 0.0, &["minecraft:coal_ore"]);
        let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 5);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(cfg.place(&ctx, &mut rng, BlockPos::new(4, 62, 4)).unwrap());
        let trace = w.take_write_trace().unwrap();
        assert!(
            trace.events.unwrap().iter().all(|ev| ev.flags == 0),
            "ore never uses the region write"
        );
        for kind in 0..6 {
            assert_eq!(w.heightmap(kind, 4, 4).unwrap(), 64, "map {kind}");
        }
        let (bytes, _) = w.encode_diff(0).unwrap();
        let d = crate::features::exec::testing_wp4::parse_diff(&bytes);
        assert!(d.chunks.iter().all(|c| c.maps.is_empty() && c.post.is_empty()));
    }

    #[test]
    fn the_height_gate_reads_the_stale_worldgen_ocean_floor_map() {
        let e = env();
        let mut w = flat_world(e, "minecraft:stone", 63);
        for chunk in 0..9 {
            // OCEAN_FLOOR (the live map) says 20, OCEAN_FLOOR_WG (the one `OreFeature` asks) still says 64
            w.set_heightmap(chunk, 3, vec![20; 256]).unwrap();
        }
        let cfg = compile("minecraft:ore", 8, 0.0, &["minecraft:coal_ore"]);
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 3);
        assert!(
            cfg.place(&ctx, &mut rng, BlockPos::new(4, 40, 4)).unwrap(),
            "size 8 at y 40: o = 37 <= 64"
        );
        // the gate is `o <= height`: at y 100 (o = 97) the stale map still refuses
        let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 3);
        assert!(!cfg.place(&ctx, &mut rng, BlockPos::new(4, 100, 4)).unwrap());
    }

    #[test]
    fn java_round_is_floor_of_x_plus_half() {
        assert_eq!(java_round(0.5), 1);
        assert_eq!(java_round(-0.5), 0);
        assert_eq!(java_round(1.5), 2);
        assert_eq!(java_round(-1.5), -1);
        assert_eq!(
            java_round(0.499_999_97),
            0,
            "Math.round(0.49999997f) is 0 (no float rounding of x + 0.5)"
        );
        assert_eq!(java_round(f32::NAN), 0);
        assert_eq!(java_round(3e9), i32::MAX);
        assert_eq!(java_round(-3e9), i32::MIN);
    }

    #[test]
    fn scattered_ore_draws_attempts_then_three_axis_offsets_with_a_spread_of_at_most_seven() {
        let e = env();
        let w = flat_world(e, "minecraft:stone", 63);
        let cfg = compile("minecraft:scattered_ore", 2, 0.0, &["minecraft:coal_ore"]);
        // nextInt(3): the bound is not a power of two, so one draw of 31 bits `bits % 3`: raw 4 gives 1 attempt... script 2
        // attempts (raw 5 % 3 = 2). Attempt 0: spread 0 -> offsets round((a - b) * 0) = 0 for any floats; attempt 1: spread 1.
        let half = 1 << 23; // nextFloat() = 0.5
        let script = [
            5, // nextInt(3) = 2
            half, half, half, half, half, half, // attempt 0: three offsets, each two floats (spread 0)
            0, half, half, half, half, half, // attempt 1: x = round((0 - 0.5) * 1) = round(-0.5) = 0; y, z = 0
        ];
        let mut rng = ScriptedRandom::new(&script);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(
            cfg.place(&ctx, &mut rng, BlockPos::new(4, 30, 4)).unwrap(),
            "scattered ore always reports success"
        );
        assert_eq!(rng.remaining(), 0);
        let trace = w.take_write_trace().unwrap();
        // the second attempt hits the same (already ore) voxel: only the first attempt rewrites stone
        assert_eq!(trace.count, 2, "one region write (section event + region event)");
        assert_eq!(
            w.state_id(BlockPos::new(4, 30, 4)).unwrap(),
            state_of(e, "minecraft:coal_ore")
        );
        // the spread of attempt k is min(k, 7): attempt 9 uses 7
        let big = compile("minecraft:scattered_ore", 12, 0.0, &["minecraft:coal_ore"]);
        let mut script = vec![12 * 4 + 1]; // nextInt(13) via 31-bit value % 13 = 10 attempts: 52 % 13 = 0 -> use 51 % 13 = 12
        script[0] = 51;
        for _ in 0..12 {
            script.extend([0, (1 << 24) - 1, 0, (1 << 24) - 1, 0, (1 << 24) - 1]);
        }
        let mut rng = ScriptedRandom::new(&script);
        let w2 = flat_world(e, "minecraft:stone", 63);
        let ctx = FeatureCtx::new(e, &w2, None);
        assert!(big.place(&ctx, &mut rng, BlockPos::new(4, 30, 4)).unwrap());
        assert_eq!(rng.remaining(), 0, "12 attempts, six draws each");
        // offsets are round((0 - ~1) * min(i, 7)) = -min(i, 7): the furthest voxel is 7 below/west/north of the origin
        assert_eq!(
            w2.state_id(BlockPos::new(4 - 7, 30 - 7, 4 - 7)).unwrap(),
            state_of(e, "minecraft:coal_ore")
        );
        assert_ne!(
            w2.state_id(BlockPos::new(4 - 8, 30 - 8, 4 - 8)).unwrap(),
            state_of(e, "minecraft:coal_ore")
        );
    }
}
