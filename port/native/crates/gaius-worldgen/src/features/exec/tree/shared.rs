//! Block-state helpers shared by the tree code: property access, tag sets, the default states of the blocks the tree
//! classes name (`Block.defaultBlockState()`), and the vanilla level predicates the tree classes use.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.TreeFeature
// mirror-of: net.minecraft.world.level.block.LeavesBlock
// mirror-of: net.minecraft.world.level.block.state.BlockBehaviour

use crate::features::exec::env::{BlockSet, ExecEnv, StateId, StateInfo};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::value::Value;

pub use super::defaults::TREE_DEFAULTS;

/// Tag sets and fluid indices the tree code reads.
#[derive(Clone, Debug)]
pub struct TreeShared {
    pub leaves: BlockSet,
    pub logs: BlockSet,
    pub replaceable_by_trees: BlockSet,
    pub prevents_nearby_leaf_decay: BlockSet,
    /// `fluid_index + 1` of `minecraft:water` (the source fluid), 0 when the image has no water state.
    pub water: u8,
    /// Block index of `minecraft:vine`.
    pub vine: u32,
    /// Block index of `minecraft:water`.
    pub water_block: u32,
}

impl TreeShared {
    pub fn new(env: &ExecEnv) -> Res<Self> {
        let water = env
            .fluid_names()
            .iter()
            .position(|n| n == "minecraft:water")
            .map_or(0, |p| (p + 1) as u8);
        Ok(Self {
            leaves: env.tag("minecraft:leaves")?.clone(),
            logs: env.tag("minecraft:logs")?.clone(),
            replaceable_by_trees: env.tag("minecraft:replaceable_by_trees")?.clone(),
            prevents_nearby_leaf_decay: env.tag("minecraft:prevents_nearby_leaf_decay")?.clone(),
            water,
            vine: env.block_index("minecraft:vine")?,
            water_block: env.block_index("minecraft:water")?,
        })
    }
}

/// Name of the property `name` of the state, if the block has it.
pub fn prop<'e>(env: &'e ExecEnv, state: StateId, name: &str) -> Option<&'e str> {
    let blocks = &env.ir.blocks;
    let st = blocks.state(u32::from(state))?;
    let block = blocks.blocks.get(st.block_index as usize)?;
    let index = block.properties.iter().position(|p| p.name == name)?;
    let ordinal = *blocks.property_values(st).get(index)?;
    block.properties[index].values.get(ordinal as usize).map(String::as_str)
}

pub fn has_prop(env: &ExecEnv, state: StateId, name: &str) -> bool {
    prop(env, state, name).is_some()
}

/// `BlockState.getValueOrElse(BooleanProperty, default)`.
pub fn bool_prop(env: &ExecEnv, state: StateId, name: &str, default: bool) -> bool {
    match prop(env, state, name) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

/// `BlockState.setValue(property, value)`; the property and value must exist (vanilla throws otherwise).
pub fn with_prop(env: &ExecEnv, state: StateId, name: &str, value: &str) -> Res<StateId> {
    env.ir
        .blocks
        .set_value(usize::from(state), name, value)
        .and_then(|g| StateId::try_from(g).ok())
        .ok_or_else(|| ExecError::Config(format!("block state has no property {name}={value}")))
}

pub fn block_name(env: &ExecEnv, state: StateId) -> Res<&str> {
    let info = env.state(state)?;
    env.ir
        .blocks
        .blocks
        .get(info.block as usize)
        .map(|b| b.name.as_str())
        .ok_or_else(|| ExecError::Registry("block index".into()))
}

/// The default state of a block by name: no properties, or the table entry; unknown defaults decline.
pub fn default_state(env: &ExecEnv, name: &str) -> Res<StateId> {
    let block = env.block_index(name)?;
    if let Some((_, props)) = TREE_DEFAULTS.iter().find(|(n, _)| *n == name) {
        let id = env.ir.blocks.state_id(block as usize, props);
        return id
            .and_then(|g| StateId::try_from(g).ok())
            .ok_or_else(|| ExecError::Registry(format!("default state of {name} is not in the image")));
    }
    env.default_state(block)
}

/// `BlockState.CODEC` (`"name"` or `{id, properties}`) with the tree default table.
pub fn state_from_value(env: &ExecEnv, value: &Value) -> Res<StateId> {
    match value {
        Value::Str(name) => default_state(env, name),
        Value::Map(fields) => {
            let mut id = None;
            let mut props: Vec<(&str, &str)> = Vec::new();
            for (k, v) in fields {
                match (k.as_str(), v) {
                    ("id", Value::Str(n)) => id = Some(n.as_str()),
                    ("properties", Value::Map(p)) => {
                        for (pk, pv) in p {
                            match pv {
                                Value::Str(s) => props.push((pk.as_str(), s.as_str())),
                                _ => return Err(ExecError::Config("block state property value".into())),
                            }
                        }
                    }
                    _ => return Err(ExecError::Config(format!("block state field {k}"))),
                }
            }
            let id = id.ok_or_else(|| ExecError::Config("block state without id".into()))?;
            let mut state = default_state(env, id)?;
            for (name, v) in props {
                // `StateHolder.codec` reads the block's own properties from the map: a key the block does not have is
                // ignored, a bad value for one it has rejects the config
                if has_prop(env, state, name) {
                    state = with_prop(env, state, name, v)?;
                }
            }
            Ok(state)
        }
        _ => Err(ExecError::Config("expected a block state".into())),
    }
}

/// A read-only view of the level for the tree code: states, tags and fluids at positions.
#[derive(Clone, Copy)]
pub struct Lvl<'a> {
    pub f: &'a FeatureCtx<'a>,
    pub sh: &'a TreeShared,
}

impl<'a> Lvl<'a> {
    #[inline]
    pub fn env(&self) -> &'a ExecEnv {
        self.f.env
    }

    #[inline]
    pub fn state_id(&self, pos: BlockPos) -> Res<StateId> {
        self.f.world.state_id(pos)
    }

    #[inline]
    pub fn info(&self, pos: BlockPos) -> Res<&'a StateInfo> {
        self.f.env.state(self.f.world.state_id(pos)?)
    }

    /// `LevelSimulatedReader.isStateAtPosition(pos, BlockState::isAir)`.
    pub fn is_air(&self, pos: BlockPos) -> Res<bool> {
        Ok(self.info(pos)?.is_air())
    }

    /// `TreeFeature.validTreePos`: air or in `#replaceable_by_trees`.
    pub fn valid_tree_pos(&self, pos: BlockPos) -> Res<bool> {
        let s = self.info(pos)?;
        Ok(s.is_air() || self.sh.replaceable_by_trees.contains(s.block))
    }

    /// `TreeFeature.isAirOrLeaves`.
    pub fn is_air_or_leaves(&self, pos: BlockPos) -> Res<bool> {
        let s = self.info(pos)?;
        Ok(s.is_air() || self.sh.leaves.contains(s.block))
    }

    pub fn is_logs(&self, pos: BlockPos) -> Res<bool> {
        Ok(self.sh.logs.contains(self.info(pos)?.block))
    }

    pub fn is_block(&self, pos: BlockPos, block: u32) -> Res<bool> {
        Ok(self.info(pos)?.block == block)
    }

    pub fn min_y(&self) -> i32 {
        self.f.world.min_y()
    }

    /// `LevelHeightAccessor.getMaxY()`.
    pub fn max_y(&self) -> i32 {
        self.f.world.min_y() + self.f.world.height() - 1
    }
}

/// `BlockState.isSolidRender()` (`Block.isShapeFullBlock(occlusionShape)`, the FBLK `OCCLUSION_FULL_FACE` bit).
pub trait StateInfoExt {
    fn solid_render(&self) -> bool;
}

impl StateInfoExt for StateInfo {
    fn solid_render(&self) -> bool {
        self.flags & crate::features::blocks::state_flags::OCCLUSION_FULL_FACE != 0
    }
}

/// The `BlockPos` helpers the tree code needs beyond `crate::features::pos::BlockPos` (`east()`, `above(n)` ...).
pub trait PosExt: Sized {
    fn east(self) -> Self;
    fn west(self) -> Self;
    fn north(self) -> Self;
    fn south(self) -> Self;
    /// `BlockPos.above(n)`.
    fn up(self, n: i32) -> Self;
    /// `BlockPos.below(n)`.
    fn down(self, n: i32) -> Self;
}

impl PosExt for BlockPos {
    fn east(self) -> Self {
        self.offset(1, 0, 0)
    }
    fn west(self) -> Self {
        self.offset(-1, 0, 0)
    }
    fn north(self) -> Self {
        self.offset(0, 0, -1)
    }
    fn south(self) -> Self {
        self.offset(0, 0, 1)
    }
    fn up(self, n: i32) -> Self {
        self.offset(0, n, 0)
    }
    fn down(self, n: i32) -> Self {
        self.offset(0, n.wrapping_neg(), 0)
    }
}
