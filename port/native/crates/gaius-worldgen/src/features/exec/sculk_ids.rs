//! WP6S: the blocks, states, tags and fluid kinds the sculk code reads, resolved once from the baked image. Anything the
//! image lacks (a block, a tag, a state) is a registry error, which declines the chunks that need the feature.
//!
// mirror-of: net.minecraft.world.level.block.Blocks
// mirror-of: net.minecraft.tags.BlockTags
// mirror-of: net.minecraft.world.level.block.MultifaceBlock
// mirror-of: net.minecraft.world.level.block.SculkCatalystBlock
// mirror-of: net.minecraft.world.level.block.SculkSensorBlock
// mirror-of: net.minecraft.world.level.block.SculkShriekerBlock

use super::env::{BlockSet, ExecEnv, StateId, StateInfo};
use super::{ExecError, Res};
use crate::features::blocks::state_flags;
use crate::features::dir::Direction;

/// `MultifaceBlock.PROPERTY_BY_DIRECTION` names, indexed by `Direction.ordinal()`.
pub const FACE_PROPERTY: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

/// The vein state code: bit 7 marks a sculk vein, bit 6 is `waterlogged`, bits 0..=5 the faces (bit = `Direction.ordinal()`).
pub const VEIN_MARK: u8 = 0x80;
pub const VEIN_WATERLOGGED: u8 = 0x40;
pub const VEIN_FACES: u8 = 0x3f;

/// Everything the sculk spreader needs from the image.
#[derive(Clone, Debug)]
pub struct SculkIds {
    pub sculk: u32,
    pub vein: u32,
    pub catalyst: u32,
    pub sensor: u32,
    pub shrieker: u32,
    pub water: u32,
    pub moving_piston: u32,
    pub sculk_state: StateId,
    pub air_state: StateId,
    pub water_state: StateId,
    /// `SculkVeinBlock` states by `faces | waterlogged << 6`.
    pub vein_by_code: [StateId; 128],
    /// Per global state id: 0 for a state that is not a sculk vein, else `VEIN_MARK | code`.
    vein_code: Vec<u8>,
    /// `Blocks.SCULK_SENSOR.defaultBlockState()` and its waterlogged variant.
    pub sensor_dry: StateId,
    pub sensor_wet: StateId,
    /// `Blocks.SCULK_SHRIEKER.defaultBlockState().setValue(CAN_SUMMON, true)` and its waterlogged variant.
    pub shrieker_dry: StateId,
    pub shrieker_wet: StateId,
    /// `BlockTags.SCULK_REPLACEABLE`, `SCULK_REPLACEABLE_WORLD_GEN`, `SCULK_GROWTH_INHIBITORS`, `FIRE`.
    pub replaceable: BlockSet,
    pub replaceable_world_gen: BlockSet,
    pub growth_inhibitors: BlockSet,
    pub fire: BlockSet,
    /// `StateInfo::fluid` of `Fluids.WATER` (the source type): 0 when the image has no water fluid.
    pub water_fluid: u8,
}

impl SculkIds {
    pub fn resolve(env: &ExecEnv) -> Res<Self> {
        let blocks = &env.ir.blocks;
        let block = |name: &str| env.block_index(name);
        let (sculk, vein, catalyst, sensor, shrieker, water, moving_piston) = (
            block("minecraft:sculk")?,
            block("minecraft:sculk_vein")?,
            block("minecraft:sculk_catalyst")?,
            block("minecraft:sculk_sensor")?,
            block("minecraft:sculk_shrieker")?,
            block("minecraft:water")?,
            block("minecraft:moving_piston")?,
        );
        let state = |b: u32, props: &[(&str, &str)]| -> Res<StateId> {
            blocks
                .state_id(b as usize, props)
                .and_then(|g| StateId::try_from(g).ok())
                .ok_or_else(|| ExecError::Registry(format!("no state of block {b} with {props:?}")))
        };
        let mut vein_by_code = [0; 128];
        let mut vein_code = vec![0u8; env.states.len()];
        for (code, slot) in vein_by_code.iter_mut().enumerate() {
            let mut props: Vec<(&str, &str)> = FACE_PROPERTY
                .iter()
                .enumerate()
                .map(|(i, n)| (*n, if code & (1 << i) != 0 { "true" } else { "false" }))
                .collect();
            props.push(("waterlogged", if code & 0x40 != 0 { "true" } else { "false" }));
            let id = state(vein, &props)?;
            *slot = id;
            let entry = vein_code
                .get_mut(usize::from(id))
                .ok_or_else(|| ExecError::Registry("vein state outside the state table".into()))?;
            *entry = VEIN_MARK | code as u8;
        }
        let sensor_state = |wet: bool| {
            state(
                sensor,
                &[
                    ("power", "0"),
                    ("sculk_sensor_phase", "inactive"),
                    ("waterlogged", if wet { "true" } else { "false" }),
                ],
            )
        };
        let shrieker_state = |wet: bool| {
            state(
                shrieker,
                &[
                    ("can_summon", "true"),
                    ("shrieking", "false"),
                    ("waterlogged", if wet { "true" } else { "false" }),
                ],
            )
        };
        let water_fluid = env
            .fluid_names()
            .iter()
            .position(|n| n == "minecraft:water")
            .map_or(0, |p| (p + 1) as u8);
        Ok(Self {
            sculk,
            vein,
            catalyst,
            sensor,
            shrieker,
            water,
            moving_piston,
            sculk_state: state(sculk, &[])?,
            air_state: env.air,
            water_state: state(water, &[("level", "0")])?,
            vein_by_code,
            vein_code,
            sensor_dry: sensor_state(false)?,
            sensor_wet: sensor_state(true)?,
            shrieker_dry: shrieker_state(false)?,
            shrieker_wet: shrieker_state(true)?,
            replaceable: env.tag("minecraft:sculk_replaceable")?.clone(),
            replaceable_world_gen: env.tag("minecraft:sculk_replaceable_world_gen")?.clone(),
            growth_inhibitors: env.tag("minecraft:sculk_growth_inhibitors")?.clone(),
            fire: env.tag("minecraft:fire")?.clone(),
            water_fluid,
        })
    }

    /// The vein code of a state (`VEIN_MARK | waterlogged | faces`), 0 for any other state.
    #[inline]
    pub fn vein_code(&self, state: StateId) -> u8 {
        self.vein_code.get(usize::from(state)).copied().unwrap_or(0)
    }

    /// `state.is(Blocks.SCULK_VEIN)`.
    #[inline]
    pub fn is_vein(&self, info: &StateInfo) -> bool {
        info.block == self.vein
    }

    /// `MultifaceBlock.hasFace(state, dir)`: false for every block without the face property (only veins reach here).
    #[inline]
    pub fn has_face(&self, state: StateId, dir: Direction) -> bool {
        let code = self.vein_code(state);
        code & VEIN_MARK != 0 && code & (1 << dir as u8) != 0
    }

    /// `FluidState.is(Fluids.WATER)`: the still water type (a source). A state of an image without water never matches.
    #[inline]
    pub fn is_water_type(&self, info: &StateInfo) -> bool {
        self.water_fluid != 0 && info.fluid == self.water_fluid
    }
}

/// `BlockState.isCollisionShapeFullBlock` as the image records it.
#[inline]
pub fn full_collision_block(info: &StateInfo) -> bool {
    info.flags & state_flags::FULL_COLLISION_BLOCK != 0
}
