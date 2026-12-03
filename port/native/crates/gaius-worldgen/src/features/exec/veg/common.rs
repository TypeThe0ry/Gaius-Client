//! Shared helpers of the WP6 bodies: reads through the region view, block state property access, fluid tests.
//!
// mirror-of: net.minecraft.world.level.block.state.BlockState
// mirror-of: net.minecraft.world.level.material.FluidState

use super::tables::{BlockKind, FLAG_COLLISION_UP_EMPTY, FLAG_FACE_OCCLUDES_BASE, FLAG_SOLID_RENDER};
use crate::features::dir::Direction;
use crate::features::exec::env::{ExecEnv, StateId, StateInfo};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::world::WorldView;
use crate::features::exec::Res;
use crate::features::pos::BlockPos;

/// `SupportType` ordinals of the sturdy mask (`bit = face * 3 + support`).
pub const SUPPORT_FULL: usize = 0;
pub const SUPPORT_CENTER: usize = 1;
pub const SUPPORT_RIGID: usize = 2;

/// `WorldGenLevel.getBlockState(pos)` as a global state id.
#[inline]
pub fn state_at(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<StateId> {
    ctx.world.state_id(pos)
}

/// The per-state data of `getBlockState(pos)`.
#[inline]
pub fn info_at<'a>(ctx: &FeatureCtx<'a>, pos: BlockPos) -> Res<&'a StateInfo> {
    ctx.env.state(ctx.world.state_id(pos)?)
}

/// `level.isEmptyBlock(pos)`: `getBlockState(pos).isAir()`.
#[inline]
pub fn is_empty_block(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
    Ok(info_at(ctx, pos)?.is_air())
}

#[inline]
pub fn face_sturdy(info: &StateInfo, face: Direction, support: usize) -> bool {
    info.sturdy & (1 << (face as usize * 3 + support)) != 0
}

/// `Block.isShapeFullBlock(state.getFaceOcclusionShape(face))`.
#[inline]
pub fn face_occludes_full(info: &StateInfo, face: Direction) -> bool {
    info.flags & (1 << (FLAG_FACE_OCCLUDES_BASE + face as u32)) != 0
}

#[inline]
pub fn solid_render(info: &StateInfo) -> bool {
    info.flags & FLAG_SOLID_RENDER != 0
}

/// `state.getCollisionShape(level, pos).getFaceShape(UP).isEmpty()`.
#[inline]
pub fn collision_up_empty(info: &StateInfo) -> bool {
    info.flags & FLAG_COLLISION_UP_EMPTY != 0
}

/// `BlockState.is(block)`.
#[inline]
pub fn is_block(info: &StateInfo, block: u32) -> bool {
    info.block == block
}

/// The fluid kind name of a state (`None` without fluid).
pub fn fluid_name<'a>(env: &'a ExecEnv, info: &StateInfo) -> Option<&'a str> {
    if info.fluid == 0 {
        None
    } else {
        env.fluid_names().get(usize::from(info.fluid) - 1).map(String::as_str)
    }
}

/// `FluidState.is(FluidTags.WATER)`: water or flowing water.
pub fn is_water_fluid(env: &ExecEnv, info: &StateInfo) -> bool {
    matches!(
        fluid_name(env, info),
        Some("minecraft:water" | "minecraft:flowing_water")
    )
}

/// `FluidState.is(Fluids.WATER)`: the source type only.
pub fn is_water_source_type(env: &ExecEnv, info: &StateInfo) -> bool {
    fluid_name(env, info) == Some("minecraft:water")
}

/// `FluidState.is(FluidTags.LAVA)`.
pub fn is_lava_fluid(env: &ExecEnv, info: &StateInfo) -> bool {
    matches!(fluid_name(env, info), Some("minecraft:lava" | "minecraft:flowing_lava"))
}

/// `LevelReader.isWaterAt(pos)`.
pub fn is_water_at(ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
    Ok(is_water_fluid(ctx.env, info_at(ctx, pos)?))
}

/// `BlockState.getBlock() instanceof ...` for the classes of [`BlockKind`].
#[inline]
pub fn block_kind(env: &ExecEnv, info: &StateInfo) -> BlockKind {
    env.veg.kinds.get(info.block as usize).copied().unwrap_or_default()
}

/// The value name of a state property (`None` when the block has no such property).
pub fn prop<'a>(env: &'a ExecEnv, state: StateId, name: &str) -> Option<&'a str> {
    let blocks = &env.ir.blocks;
    let st = blocks.states.get(usize::from(state))?;
    let block = blocks.blocks.get(st.block_index as usize)?;
    let pos = block.properties.iter().position(|p| p.name == name)?;
    let ordinal = *blocks.property_values(st).get(pos)? as usize;
    block.properties[pos].values.get(ordinal).map(String::as_str)
}

/// The number of values of a property of the state's block (`None` when the block has no such property).
pub fn prop_len(env: &ExecEnv, state: StateId, name: &str) -> Option<usize> {
    let blocks = &env.ir.blocks;
    let st = blocks.states.get(usize::from(state))?;
    let block = blocks.blocks.get(st.block_index as usize)?;
    block.properties.iter().find(|p| p.name == name).map(|p| p.values.len())
}

/// `BlockState.hasProperty(property)` by name.
pub fn has_prop(env: &ExecEnv, state: StateId, name: &str) -> bool {
    prop(env, state, name).is_some()
}

/// `BlockState.setValue` / `trySetValue` by name: `None` when the block has no such property or value.
pub fn with_prop(env: &ExecEnv, state: StateId, name: &str, value: &str) -> Option<StateId> {
    let id = env.ir.blocks.set_value(usize::from(state), name, value)?;
    StateId::try_from(id).ok()
}

/// `BlockState.trySetValue`: the state itself when the property or value does not exist.
pub fn try_with_prop(env: &ExecEnv, state: StateId, name: &str, value: &str) -> StateId {
    with_prop(env, state, name, value).unwrap_or(state)
}

/// `Boolean` property value as a bool (`None` when absent).
pub fn prop_bool(env: &ExecEnv, state: StateId, name: &str) -> Option<bool> {
    prop(env, state, name).map(|v| v == "true")
}

/// The property value name of a boolean.
pub const fn bool_name(b: bool) -> &'static str {
    if b {
        "true"
    } else {
        "false"
    }
}

/// `Block.isFaceFull(state.getCollisionShape(level, pos), UP)`.
#[inline]
pub fn collision_up_full(info: &StateInfo) -> bool {
    info.flags & super::tables::FLAG_COLLISION_UP_FULL != 0
}

/// `MultifaceBlock.canAttachTo(level, dir, pos, state)` for the state at the neighbour: the support or collision shape
/// of the neighbour has a full face towards the attaching block, `face` = `dir.getOpposite()`.
#[inline]
pub fn can_attach_face(info: &StateInfo, face: Direction) -> bool {
    info.flags & (1 << (super::tables::FLAG_CAN_ATTACH_BASE + face as u32)) != 0
}

/// Whether the image carries the fork A baker bits (48..54): a stone state attaches on every side. An image baked
/// before them leaves those bits clear, and the features that read them are then reported as missing (never run with
/// a silently empty table).
pub fn has_attach_bits(env: &ExecEnv) -> bool {
    let probe = env
        .block_index("minecraft:stone")
        .ok()
        .and_then(|b| env.default_state(b).ok())
        .and_then(|s| env.state(s).ok());
    probe.is_some_and(|i| can_attach_face(i, Direction::Up) && collision_up_full(i))
}

/// Test support of the WP6 bodies (fork A additions): an environment whose state flags carry the baked bits of the
/// WP6 baker even when the committed image predates them, hand-made worlds, scripted raw random values.
#[cfg(test)]
pub mod test_support {
    use std::sync::OnceLock;

    use crate::features::exec::env::{ExecEnv, StateId};
    use crate::features::exec::world::{SnapshotWorld, WorldView};
    use crate::features::ir::FeatureIr;
    use crate::features::pos::BlockPos;
    use crate::features::value::Value;

    /// The committed image (or `GAIUS_FEATURES_GFIR`) with the baker bits derived from the older flags when absent:
    /// a full collision block has a full collision UP face and attaches on every side; a full occlusion block occludes
    /// every face. Real blocks of the image only: no state is invented.
    pub fn env() -> &'static ExecEnv {
        static ENV: OnceLock<ExecEnv> = OnceLock::new();
        ENV.get_or_init(|| {
            let mut env = ExecEnv::new(
                FeatureIr::decode_complete(crate::features::exec::testing::canonical_gfir_bytes())
                    .expect("decode gfir"),
            )
            .expect("env");
            let stone = env.block_index("minecraft:stone").expect("stone");
            let probe = env.states.iter().find(|s| s.block == stone).expect("stone state").flags;
            if probe & (1 << 49) == 0 {
                for s in &mut env.states {
                    if s.flags & (1 << 5) != 0 {
                        s.flags |= 1 << 48;
                        for f in 0..6 {
                            s.flags |= 1 << (49 + f);
                        }
                    }
                    if s.flags & (1 << 6) != 0 {
                        for f in 0..6 {
                            s.flags |= 1 << (8 + f);
                        }
                    }
                }
            }
            // two synthetic asymmetric supports (whatever the image says for these two states): attachable only on the
            // WEST face / only on the EAST face, to test which side of the neighbour the attach test reads
            for (state, bit) in [(west_only_state(&env), 4u32), (east_only_state(&env), 5u32)] {
                let flags = &mut env.states[usize::from(state)].flags;
                *flags &= !(0x3f << 49);
                *flags |= 1 << (49 + bit);
            }
            env
        })
    }

    fn stairs(env: &ExecEnv, facing: &str) -> StateId {
        state_with(
            env,
            "minecraft:stone_stairs",
            &[
                ("facing", facing),
                ("half", "bottom"),
                ("shape", "straight"),
                ("waterlogged", "false"),
            ],
        )
    }

    /// A stair state patched to attach only on its WEST face (see [`env`]).
    pub fn west_only_state(env: &ExecEnv) -> StateId {
        stairs(env, "east")
    }

    /// A stair state patched to attach only on its EAST face (see [`env`]).
    pub fn east_only_state(env: &ExecEnv) -> StateId {
        stairs(env, "west")
    }

    pub fn s(v: &str) -> Value {
        Value::Str(v.to_owned())
    }

    pub fn map(fields: &[(&str, Value)]) -> Value {
        let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Map(f)
    }

    pub fn state_of(env: &ExecEnv, name: &str) -> StateId {
        env.default_state(env.block_index(name).unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn state_with(env: &ExecEnv, name: &str, props: &[(&str, &str)]) -> StateId {
        let mut st = state_of(env, name);
        for (k, v) in props {
            st = super::with_prop(env, st, k, v).unwrap_or_else(|| panic!("{name} has no {k}={v}"));
        }
        st
    }

    pub fn biome_id(env: &ExecEnv, name: &str) -> u16 {
        env.ir
            .biomes
            .biomes
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.global_id as u16)
            .unwrap_or_else(|| panic!("biome {name}"))
    }

    /// Chunk (0, 0) window: `ground` up to and including `surface`, air above, all six heightmaps at `surface + 1`.
    pub fn flat(env: &ExecEnv, ground: &str, surface: i32, biome: &str) -> SnapshotWorld {
        let mut w =
            SnapshotWorld::filled(env, (0, 0), (-64, 384, 63), env.air, biome_id(env, biome), 12345).expect("world");
        let id = state_of(env, ground);
        for x in -16..32 {
            for z in -16..32 {
                for y in -64..=surface {
                    w.set_state(BlockPos::new(x, y, z), id).expect("set");
                }
            }
        }
        for chunk in 0..9 {
            for kind in 0..6u8 {
                w.set_heightmap(chunk, kind, vec![surface + 1; 256]).expect("map");
            }
        }
        w
    }

    pub fn fill(w: &mut SnapshotWorld, from: BlockPos, to: BlockPos, state: StateId) {
        for x in from.x..=to.x {
            for y in from.y..=to.y {
                for z in from.z..=to.z {
                    w.set_state(BlockPos::new(x, y, z), state).expect("fill");
                }
            }
        }
    }

    /// `(position, state, flags)` of the region writes since `begin_write_trace(true)`, in order.
    pub fn region_writes(w: &SnapshotWorld) -> Vec<(BlockPos, StateId, i32)> {
        w.take_write_trace()
            .and_then(|t| t.events)
            .unwrap_or_default()
            .iter()
            .filter(|e| e.flags & 0x1000 != 0)
            .map(|e| (e.pos, e.state, e.flags & 0xfff))
            .collect()
    }

    /// The raw `next(31)` / `next(32)` value that makes `nextInt(bound)` return `k` (`bound` positive).
    pub fn raw_index(bound: i32, k: i32) -> i32 {
        assert!((0..bound).contains(&k));
        if bound & (bound - 1) == 0 {
            (i64::from(k) * (1i64 << 31) / i64::from(bound)) as i32
        } else {
            k
        }
    }

    /// The raw 24-bit value whose `nextFloat()` is `k / 2^24`.
    pub fn raw_float(k: i32) -> i32 {
        k
    }

    pub fn at(w: &SnapshotWorld, x: i32, y: i32, z: i32) -> StateId {
        w.state_id(BlockPos::new(x, y, z)).expect("read")
    }
}

/// Config fuzz of the fork A feature types: mutated copies of the real configurations must compile to a rejection or run
/// and decline or place without a panic, and the diff of whatever was written is a valid frame. The iteration count is
/// `GAIUS_FEATURES_FUZZ_A` (default 4000).
#[cfg(test)]
mod fuzz_a {
    use gaius_noise::random::RandomKind;

    use super::test_support::env;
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
                        "minecraft:glow_lichen",
                        "minecraft:sculk_vein",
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
                        fields.push(("search_range".to_owned(), Value::I32(rng.next() as i32)));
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
    fn mutated_fork_a_configs_decline_or_run_but_never_panic() {
        let e = env();
        let frame = std::fs::read(fixture_dir().join("chunk-987654321-1-1.fsn1")).unwrap();
        const TYPES: [&str; 4] = [
            "minecraft:multiface_growth",
            "minecraft:underwater_magma",
            "minecraft:freeze_top_layer",
            "minecraft:vines",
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
        assert!(seeds.len() >= 4, "{}", seeds.len());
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
        let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ_A")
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
            "fork A config fuzz: {iterations} mutated configs, {rejected} rejected at compile, {compiled} compiled ({ran} ran, {declined} declined), 0 panics"
        );
        assert!(rejected > 0 && ran > 0);
    }
}

/// Config fuzz of the fork B feature types (speleothem, speleothem_cluster, root_system, vegetation_patch,
/// waterlogged_vegetation_patch): mutated copies of the real configurations (root systems with their tree replaced by a
/// plain block so that they compile) must compile to a rejection or run and decline or place without a panic, and the
/// diff of whatever was written is a valid frame. The iteration count is `GAIUS_FEATURES_FUZZ_B` (default 4000).
#[cfg(test)]
mod fuzz_b {
    use gaius_noise::random::RandomKind;

    use super::test_support::env;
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
                    const X: [i32; 14] = [i32::MIN, -1, 0, 1, 2, 3, 12, 20, 64, 65, 128, 513, 4097, i32::MAX];
                    *n = X[rng.below(X.len())];
                }
                Value::F32(f) => {
                    const X: [f32; 10] = [
                        f32::NAN,
                        f32::INFINITY,
                        -1.0,
                        -0.0,
                        0.0,
                        0.3,
                        0.5,
                        1.0,
                        1.000_000_1,
                        f32::MAX,
                    ];
                    *f = X[rng.below(X.len())];
                }
                Value::F64(f) => {
                    const X: [f64; 6] = [f64::NAN, f64::INFINITY, -1.0, 0.0, 0.5, 1e9];
                    *f = X[rng.below(X.len())];
                }
                Value::Bool(b) => *b = !*b,
                Value::Str(s) => {
                    const X: [&str; 9] = [
                        "",
                        "minecraft:air",
                        "minecraft:water",
                        "minecraft:stone",
                        "minecraft:dripstone_block",
                        "minecraft:pointed_dripstone",
                        "#minecraft:air",
                        "#minecraft:base_stone_overworld",
                        "floor",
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
                        fields.push(("surface".to_owned(), Value::Str("ceiling".to_owned())));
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

    /// Replaces the tree of a root system by a plain block placed feature.
    fn with_block_tree(v: &Value) -> Value {
        let mut v = v.clone();
        if let Value::Map(fields) = &mut v {
            for (k, x) in fields.iter_mut() {
                if k == "feature" {
                    let block = Value::Map(vec![
                        (
                            "to_place".to_owned(),
                            Value::Map(vec![("id".to_owned(), Value::Str("minecraft:moss_block".to_owned()))]),
                        ),
                        ("type".to_owned(), Value::Str("minecraft:simple_block".to_owned())),
                    ]);
                    *x = Value::Map(vec![
                        ("feature".to_owned(), block),
                        ("placement".to_owned(), Value::List(Vec::new())),
                    ]);
                }
            }
        }
        v
    }

    #[test]
    fn mutated_fork_b_configs_decline_or_run_but_never_panic() {
        let e = env();
        let frame = std::fs::read(fixture_dir().join("chunk-987654321-1-1.fsn1")).unwrap();
        const TYPES: [&str; 5] = [
            "minecraft:speleothem",
            "minecraft:speleothem_cluster",
            "minecraft:root_system",
            "minecraft:vegetation_patch",
            "minecraft:waterlogged_vegetation_patch",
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
                .map(|n| {
                    if matches!(&n.value, Value::Map(f) if f.iter().any(|(k, v)| k == "type" && matches!(v, Value::Str(s) if s == "minecraft:root_system")))
                    {
                        with_block_tree(&n.value)
                    } else {
                        n.value.clone()
                    }
                })
                .collect();
        assert!(seeds.len() >= 8, "{}", seeds.len());
        let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ_B")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4000);
        let mut rng = Xs(0x2545_f491_4f6c_dd1d);
        let mut world = SnapshotWorld::decode(&frame, e).unwrap();
        let (mut rejected, mut compiled, mut ran, mut declined, mut changed) = (0usize, 0usize, 0usize, 0usize, 0usize);
        for i in 0..iterations {
            let mut value = seeds[rng.below(seeds.len())].clone();
            for _ in 0..1 + rng.below(3) {
                let mut target = rng.below(count(&value));
                mutate(&mut value, &mut target, &mut rng);
            }
            match FeatureSlot::compile(e, &value) {
                FeatureSlot::Implemented(f) => {
                    compiled += 1;
                    world.decode_into(&frame, e).unwrap();
                    let ctx = FeatureCtx::new(e, &world, None);
                    let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, i as i64);
                    let origin = match rng.below(10) {
                        0 => BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
                        1 => BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
                        2 => BlockPos::new(20, i32::MAX, 20),
                        _ => BlockPos::new(
                            16 + rng.below(16) as i32,
                            -50 + rng.below(140) as i32,
                            16 + rng.below(16) as i32,
                        ),
                    };
                    match f.place(&ctx, &mut random, origin) {
                        Ok(_) => ran += 1,
                        Err(_) => declined += 1,
                    }
                    let diff = world.encode_diff(0).unwrap().0;
                    validate_diff(&diff).unwrap();
                    changed += usize::from(world.non_empty_sections() > 0 && diff.len() > 400);
                }
                FeatureSlot::NotImplemented(_) | FeatureSlot::Broken(_) => rejected += 1,
            }
        }
        eprintln!(
            "fork B config fuzz: {iterations} mutated configs, {rejected} rejected at compile, {compiled} compiled ({ran} ran, {declined} declined), {changed} with a non-trivial diff, 0 panics"
        );
        assert!(rejected > 0 && ran > 0);
    }
}
