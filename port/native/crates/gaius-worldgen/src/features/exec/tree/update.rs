//! `BlockState.updateShape(level, ticks, pos, direction, neighbourPos, neighbourState, random)` for the block classes
//! that occur along the faces of a placed tree. A class the image flags as overriding `updateShape` and that is not
//! transcribed here declines the chunk (never a guess); a class without an override is the identity.
//!
// mirror-of: net.minecraft.world.level.block.LeavesBlock
// mirror-of: net.minecraft.world.level.block.state.BlockBehaviour

use super::place::P;
use crate::features::blocks::state_flags::FULL_COLLISION_BLOCK;
use crate::features::dir::Direction;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::spring::{FLUID_ID_LAVA, FLUID_ID_WATER};
use crate::features::exec::survive::{SurviveKind, SurviveRules, SurviveState, VanillaSurvive};
use crate::features::exec::veg::common::{can_attach_face, collision_up_full, face_sturdy, SUPPORT_FULL};
use crate::features::exec::world::TickKind;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;

use super::shared::{self, bool_prop, prop};

const SHULKER_BOX_BLOCKS: &[&str] = &[
    "minecraft:black_shulker_box",
    "minecraft:blue_shulker_box",
    "minecraft:brown_shulker_box",
    "minecraft:cyan_shulker_box",
    "minecraft:gray_shulker_box",
    "minecraft:green_shulker_box",
    "minecraft:light_blue_shulker_box",
    "minecraft:light_gray_shulker_box",
    "minecraft:lime_shulker_box",
    "minecraft:magenta_shulker_box",
    "minecraft:orange_shulker_box",
    "minecraft:pink_shulker_box",
    "minecraft:purple_shulker_box",
    "minecraft:red_shulker_box",
    "minecraft:shulker_box",
    "minecraft:white_shulker_box",
    "minecraft:yellow_shulker_box",
];

const WOODEN_FENCE_BLOCKS: &[&str] = &[
    "minecraft:oak_fence",
    "minecraft:acacia_fence",
    "minecraft:dark_oak_fence",
    "minecraft:pale_oak_fence",
    "minecraft:spruce_fence",
    "minecraft:birch_fence",
    "minecraft:jungle_fence",
    "minecraft:crimson_fence",
    "minecraft:warped_fence",
    "minecraft:mangrove_fence",
    "minecraft:bamboo_fence",
    "minecraft:cherry_fence",
    "minecraft:poplar_fence",
];

const MAINTAINS_FARMLAND_BLOCKS: &[&str] = &[
    "minecraft:pumpkin_stem",
    "minecraft:attached_pumpkin_stem",
    "minecraft:melon_stem",
    "minecraft:attached_melon_stem",
    "minecraft:beetroots",
    "minecraft:carrots",
    "minecraft:potatoes",
    "minecraft:torchflower_crop",
    "minecraft:torchflower",
    "minecraft:pitcher_crop",
    "minecraft:wheat",
    "minecraft:moving_piston",
    "minecraft:acacia_fence_gate",
    "minecraft:birch_fence_gate",
    "minecraft:dark_oak_fence_gate",
    "minecraft:pale_oak_fence_gate",
    "minecraft:jungle_fence_gate",
    "minecraft:oak_fence_gate",
    "minecraft:spruce_fence_gate",
    "minecraft:crimson_fence_gate",
    "minecraft:warped_fence_gate",
    "minecraft:mangrove_fence_gate",
    "minecraft:bamboo_fence_gate",
    "minecraft:cherry_fence_gate",
    "minecraft:poplar_fence_gate",
];

/// `BlockState.updateShape` of `state` at `pos` for the neighbour `neighbour` (state `nstate`) in direction `dir`.
pub fn update_shape<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    npos: BlockPos,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let _ = (dir, npos);
    let env = p.lv.env();
    let Some(behavior) = env.ir.state_behavior(u32::from(state)) else {
        return Err(ExecError::Registry("block class without a behaviour row".into()));
    };
    if !behavior.overrides_update_shape() {
        return Ok(state);
    }
    let info = env.state(state)?;
    if p.cfg.sh.leaves.contains(info.block) && prop(env, state, "distance").is_some() {
        return leaves(p, state, nstate, pos);
    }
    match behavior.name.as_str() {
        "BambooStalkBlock" => bamboo_stalk(p, state, dir, nstate, pos),
        "BambooSaplingBlock" => bamboo_sapling(p, state, dir, nstate, pos),
        "BedBlock" | "StrawBedBlock" => bed(p, state, dir, nstate),
        "CreakingHeartBlock" => creaking_heart(p, state, pos),
        "CampfireBlock" => campfire(p, state, dir, nstate, pos),
        "ChestBlock" => chest(p, state, dir, nstate, pos),
        "PointedDripstoneBlock" | "SulfurSpikeBlock" => speleothem(p, state, dir, pos),
        "WallBlock" => wall(p, state, dir, nstate, pos),
        "IronBarsBlock" | "StainedGlassPaneBlock" => {
            iron_bars(p, state, dir, nstate, pos, mutant("update-iron-bars-skips-water-tick"))
        }
        "SlabBlock" => slab(p, state, pos, mutant("update-slab-skips-water-tick")),
        "TrapDoorBlock" | "WeatheringCopperTrapDoorBlock" => trapdoor(p, state, pos),
        "FarmlandBlock" => farmland(p, state, dir, pos),
        "TorchBlock" | "RedstoneTorchBlock" => torch(p, state, dir, pos),
        "CropBlock" | "CarrotBlock" | "BeetrootBlock" | "PotatoBlock" | "TorchflowerCropBlock" => crop(p, state, pos),
        "StemBlock" => stem(p, state, pos),
        "VineBlock" => vine(p, state, dir, pos),
        "SculkVeinBlock" | "GlowLichenBlock" => multiface(p, state, dir, nstate, pos),
        "SnowyBlock" | "SpreadingSnowyBlock" | "GrassBlock" | "MyceliumBlock" => snowy(p, state, dir, nstate),
        "MangroveRootsBlock" => {
            if bool_prop(env, state, "waterlogged", false) {
                p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
            }
            Ok(state)
        }
        "LiquidBlock" => liquid(p, state, dir, nstate, pos),
        "LeafLitterBlock" => {
            // VegetationBlock.updateShape with LeafLitterBlock.canSurvive: the block below has a sturdy full top face
            let below = p.lv.info(pos.below())?;
            Ok(if below.face_sturdy_full(Direction::Up as usize) {
                state
            } else {
                env.air
            })
        }
        "CarpetBlock" => {
            // CarpetBlock.updateShape: the block below must not be empty (isEmptyBlock: air)
            Ok(if p.lv.info(pos.below())?.is_air() {
                env.air
            } else {
                state
            })
        }
        "MangrovePropaguleBlock" => {
            if bool_prop(env, state, "waterlogged", false) {
                p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
            }
            let hanging = bool_prop(env, state, "hanging", false);
            let st = SurviveState {
                block: info.block,
                kind: SurviveKind::MangrovePropagule,
                hanging,
            };
            let survives = VanillaSurvive.can_survive(&p.lv.f.pctx, &st, pos)?;
            // the propagule drops itself towards UP, then VegetationBlock.updateShape tests canSurvive for every direction
            Ok(if survives { state } else { env.air })
        }
        "DoublePlantBlock" | "TallFlowerBlock" | "TallSeagrassBlock" => double_plant(p, state, dir, nstate, pos),
        "SnowLayerBlock" => snow_layer(p, state, pos),
        "SeagrassBlock" => seagrass(p, state, pos),
        "PathBlock" => path(p, state, dir, pos),
        "FenceBlock" => fence(p, state, dir, nstate, npos, pos),
        "StairBlock" | "WeatheringCopperStairBlock" => stair(p, state, dir, pos),
        "WallTorchBlock" | "RedstoneWallTorchBlock" => wall_torch(p, state, dir, nstate, pos),
        "HangingMossBlock" => hanging_moss(p, state, pos),
        "MossyCarpetBlock" => mossy_carpet(p, state, pos),
        "BushBlock"
        | "FireflyBushBlock"
        | "DryVegetationBlock"
        | "ShortDryGrassBlock"
        | "TallDryGrassBlock"
        | "TallGrassBlock"
        | "FlowerBedBlock"
        | "FlowerBlock"
        | "EyeblossomBlock"
        | "SweetBerryBushBlock" => {
            // VegetationBlock.updateShape: the block below must be in #supports_vegetation
            let below = p.lv.info(pos.below())?;
            let dry = matches!(
                behavior.name.as_str(),
                "DryVegetationBlock" | "ShortDryGrassBlock" | "TallDryGrassBlock"
            );
            let tag = if dry {
                "minecraft:supports_dry_vegetation"
            } else {
                "minecraft:supports_vegetation"
            };
            let ok = env.tag(tag)?.contains(below.block);
            let ignored_support = dry && mutant("update-dry-grass-ignores-support");
            let ignored_berry_support =
                behavior.name == "SweetBerryBushBlock" && mutant("update-sweet-berry-bush-ignores-support");
            Ok(if ok || ignored_support || ignored_berry_support {
                state
            } else {
                env.air
            })
        }
        "SugarCaneBlock" => {
            let st = SurviveState {
                block: info.block,
                kind: SurviveKind::SugarCane,
                hanging: false,
            };
            if !VanillaSurvive.can_survive(&p.lv.f.pctx, &st, pos)? {
                let block = env.ir.blocks.blocks[info.block as usize].registry_id;
                p.lv.f.world.schedule_tick(TickKind::Block, block, pos)?;
            }
            Ok(state)
        }
        "LilyPadBlock" => Ok(
            if crate::features::exec::veg::survive::can_survive(p.lv.f, state, pos)? {
                state
            } else {
                env.air
            },
        ),
        "MushroomBlock" => {
            // MushroomBlock.canSurvive: the baked tag overrides brightness; otherwise vanilla requires raw brightness < 13
            // and a solid-render support. FEATURES windows have the probed raw brightness of 15.
            let survives = crate::features::exec::veg::survive::can_survive(p.lv.f, state, pos)?;
            if survives || mutant("update-mushroom-ignores-brightness") {
                Ok(state)
            } else {
                Ok(env.air)
            }
        }
        "CocoaBlock" => {
            let facing = shared::prop(env, state, "facing").unwrap_or("north");
            let facing_dir = match facing {
                "north" => Direction::North,
                "south" => Direction::South,
                "east" => Direction::East,
                _ => Direction::West,
            };
            if dir == facing_dir || mutant("update-cocoa-direction") {
                let support = p.lv.info(pos.relative(facing_dir))?;
                if !env.tag("minecraft:supports_cocoa")?.contains(support.block) {
                    return Ok(env.air);
                }
            }
            Ok(state)
        }
        "ShelfMushroomBlock" => {
            let facing = shared::prop(env, state, "facing").unwrap_or("north");
            let facing_dir = match facing {
                "north" => Direction::North,
                "south" => Direction::South,
                "east" => Direction::East,
                _ => Direction::West,
            };
            if dir == facing_dir.opposite() && !mutant("update-shelf-direction") {
                let back = p.lv.info(pos.relative(facing_dir.opposite()))?;
                if !back.face_sturdy_full(facing_dir as usize) {
                    return Ok(env.air);
                }
            }
            Ok(state)
        }
        "BeehiveBlock" => {
            // only a neighbouring fire reaches the block entity; fire does not exist during generation
            if shared::block_name(env, nstate)?.ends_with("fire") {
                return Err(ExecError::Unsupported("beehive next to fire".into()));
            }
            Ok(state)
        }
        "FallingBlock" | "SandBlock" | "ColoredFallingBlock" => {
            let block = env
                .ir
                .blocks
                .blocks
                .get(info.block as usize)
                .ok_or_else(|| ExecError::Registry("block index".into()))?;
            p.lv.f.world.schedule_tick(TickKind::Block, block.registry_id, pos)?;
            Ok(state)
        }
        "HugeMushroomBlock" => {
            if env.state(nstate)?.block == info.block && !mutant("update-huge-mushroom-face") {
                let name = match dir {
                    Direction::Down => "down",
                    Direction::Up => "up",
                    Direction::North => "north",
                    Direction::South => "south",
                    Direction::West => "west",
                    Direction::East => "east",
                };
                return shared::with_prop(env, state, name, "false");
            }
            Ok(state)
        }
        _ => Err(ExecError::Unsupported(format!("updateShape of {}", behavior.name))),
    }
}

/// `SpeleothemBlock.updateShape` and `calculateSpeleothemThickness`, inherited by both speleothem blocks.
fn speleothem<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, pos: BlockPos) -> Res<StateId> {
    waterlogged_tick(p, state, pos, false)?;
    if !matches!(dir, Direction::Up | Direction::Down) {
        return Ok(state);
    }

    let env = p.lv.env();
    let block = env.state(state)?.block;
    let id = env.ir.blocks.blocks[block as usize].registry_id;
    let tip = match prop(env, state, "vertical_direction") {
        Some("up") => Direction::Up,
        Some("down") => Direction::Down,
        _ => {
            return Err(ExecError::Unsupported(
                "speleothem without a vertical tip direction".into(),
            ))
        }
    };
    if tip == Direction::Down {
        // WorldGenTickAccess queries the proto chunk's existing and newly scheduled block ticks.
        let core = p.lv.f.world.core();
        if core.existing.contains(&(0, id, pos.x, pos.y, pos.z))
            || core
                .new_block_ticks
                .iter()
                .flatten()
                .any(|tick| tick.id == id && tick.pos == pos)
        {
            return Ok(state);
        }
    }

    let back = tip.opposite();
    if dir == back {
        let support = p.lv.state_id(pos.relative(back))?;
        let info = env.state(support)?;
        if env.ir.blocks.blocks[info.block as usize].class_name == "MovingPistonBlock" {
            return Err(ExecError::Unsupported("speleothem support from a moving piston".into()));
        }
        if !face_sturdy(info, tip, SUPPORT_FULL)
            && !(info.block == block && speleothem_with_direction(env, support, tip)?)
        {
            // Vanilla schedules delay 2 (down) or 1 (up). ProtoChunkTicks stores delay 0 for both.
            p.lv.f.world.schedule_tick(TickKind::Block, id, pos)?;
            return Ok(state);
        }
    }

    // Vanilla reads the live level on both sides instead of using the passed neighbour state.
    let forward = p.lv.state_id(pos.relative(tip))?;
    let thickness = if env.state(forward)?.block == block && speleothem_with_direction(env, forward, back)? {
        if prop(env, state, "thickness") == Some("tip_merge") || prop(env, forward, "thickness") == Some("tip_merge") {
            "tip_merge"
        } else {
            "tip"
        }
    } else if !speleothem_with_direction(env, forward, tip)? {
        "tip"
    } else {
        match prop(env, forward, "thickness") {
            Some("tip" | "tip_merge") => "frustum",
            Some("frustum" | "middle" | "base") => {
                if speleothem_with_direction(env, p.lv.state_id(pos.relative(back))?, tip)? {
                    "middle"
                } else {
                    "base"
                }
            }
            _ => {
                return Err(ExecError::Unsupported(
                    "speleothem neighbour without a known thickness".into(),
                ))
            }
        }
    };
    shared::with_prop(env, state, "thickness", thickness)
}

fn speleothem_with_direction(env: &ExecEnv, state: StateId, direction: Direction) -> Res<bool> {
    let expected = if direction == Direction::Up { "up" } else { "down" };
    let matches_direction = prop(env, state, "vertical_direction") == Some(expected);
    match env.tag("minecraft:speleothems") {
        Ok(tag) => Ok(matches_direction && tag.contains(env.state(state)?.block)),
        // Older images omit this tag. A direction match could affect the result, so decline it.
        Err(_) if matches_direction => Err(ExecError::Unsupported(
            "speleothem requires #minecraft:speleothems".into(),
        )),
        Err(_) => Ok(false),
    }
}

/// `BambooStalkBlock.updateShape`: schedule a tick for invalid support, then grow one AGE step from a taller stalk above.
fn bamboo_stalk<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    let info = env.state(state)?;
    let below = p.lv.info(pos.below())?;
    if !env.tag("minecraft:supports_bamboo")?.contains(below.block) && !mutant("update-bamboo-stalk-skips-invalid-tick")
    {
        let block = env.ir.blocks.blocks[info.block as usize].registry_id;
        p.lv.f.world.schedule_tick(TickKind::Block, block, pos)?;
    }

    if dir == Direction::Up && env.state(nstate)?.block == info.block {
        let age = prop(env, state, "age")
            .and_then(|value| value.parse::<i32>().ok())
            .ok_or_else(|| ExecError::Registry("BambooStalkBlock state lacks AGE".into()))?;
        let neighbour_age = prop(env, nstate, "age")
            .and_then(|value| value.parse::<i32>().ok())
            .ok_or_else(|| ExecError::Registry("BambooStalkBlock neighbour lacks AGE".into()))?;
        if neighbour_age > age && !mutant("update-bamboo-stalk-skips-age-cycle") {
            return shared::with_prop(env, state, "age", &(age + 1).to_string());
        }
    }
    Ok(state)
}

/// The frozen 26.3 GFIR omits these vanilla tags; use its bindings when present, otherwise the corresponding jar data.
fn update_tag_contains(env: &ExecEnv, tag: &str, block: u32) -> Res<bool> {
    if let Ok(set) = env.tag(tag) {
        return Ok(set.contains(block));
    }
    let name = &env.ir.blocks.blocks[block as usize].name;
    match tag {
        "minecraft:supports_crops" | "minecraft:supports_melon_stem" | "minecraft:supports_pumpkin_stem" => {
            Ok(name == "minecraft:farmland")
        }
        "minecraft:maintains_farmland" => Ok(MAINTAINS_FARMLAND_BLOCKS.contains(&name.as_str())),
        _ => Err(ExecError::Registry(format!(
            "block tag {tag} is not baked into the image"
        ))),
    }
}

/// `BambooSaplingBlock.updateShape`: invalid support removes it immediately; an upward bamboo neighbour grows it.
fn bamboo_sapling<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    let below = p.lv.info(pos.below())?;
    if !env.tag("minecraft:supports_bamboo")?.contains(below.block) {
        return Ok(if mutant("update-bamboo-sapling-keeps-invalid") {
            state
        } else {
            env.air
        });
    }
    if dir == Direction::Up
        && env.state(nstate)?.block == env.block_index("minecraft:bamboo")?
        && !mutant("update-bamboo-sapling-skips-growth")
    {
        return env.default_state(env.block_index("minecraft:bamboo")?);
    }
    Ok(state)
}

/// `TrapDoorBlock.updateShape`: waterlogged trapdoors schedule a water tick for every neighbour update.
fn trapdoor<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    if bool_prop(env, state, "waterlogged", false) && !mutant("update-trapdoor-skips-water-tick") {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    Ok(state)
}

/// `FarmlandBlock.updateShape`: an unsupported solid cover queues a block tick only when the neighbour above changes.
fn farmland<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, pos: BlockPos) -> Res<StateId> {
    if dir == Direction::Up {
        let env = p.lv.env();
        let above = p.lv.info(pos.above())?;
        let maintained = update_tag_contains(env, "minecraft:maintains_farmland", above.block)?;
        if above.solid() && !maintained && !mutant("update-farmland-skips-invalid-tick") {
            let block = env.state(state)?.block;
            let id = env.ir.blocks.blocks[block as usize].registry_id;
            p.lv.f.world.schedule_tick(TickKind::Block, id, pos)?;
        }
    }
    Ok(state)
}

/// `BaseTorchBlock.updateShape`: a standing torch drops if its lower support cannot support the center face.
fn torch<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, pos: BlockPos) -> Res<StateId> {
    if dir == Direction::Down {
        let below = p.lv.info(pos.below())?;
        if !face_sturdy(below, Direction::Up, crate::features::exec::veg::common::SUPPORT_CENTER)
            && !mutant("update-torch-keeps-without-support")
        {
            return Ok(p.lv.env().air);
        }
    }
    Ok(state)
}

/// `CropBlock.canSurvive` checks raw brightness before `VegetationBlock.canSurvive` checks the support.
fn crop<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    if crate::features::exec::veg::survive::raw_brightness(p.lv.f, pos)? < 8 {
        return Ok(env.air);
    }
    let below = p.lv.info(pos.below())?;
    let supported = update_tag_contains(env, "minecraft:supports_crops", below.block)?;
    Ok(if supported || mutant("update-crop-ignores-survival") {
        state
    } else {
        env.air
    })
}

/// `StemBlock.mayPlaceOn` uses the configured support tag without reading brightness.
fn stem<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    let block = env.state(state)?.block;
    let tag = match env.ir.blocks.blocks[block as usize].name.as_str() {
        "minecraft:melon_stem" => "minecraft:supports_melon_stem",
        "minecraft:pumpkin_stem" => "minecraft:supports_pumpkin_stem",
        _ => return Err(ExecError::Registry("unknown stem support tag".into())),
    };
    let below = p.lv.info(pos.below())?;
    Ok(if update_tag_contains(env, tag, below.block)? {
        state
    } else {
        env.air
    })
}

/// `AbstractBedBlock.updateShape`: validate the partner only on the half-facing side and copy its occupied property.
fn bed<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, nstate: StateId) -> Res<StateId> {
    let env = p.lv.env();
    let part = prop(env, state, "part").ok_or_else(|| ExecError::Registry("bed state lacks PART".into()))?;
    let facing = prop(env, state, "facing").ok_or_else(|| ExecError::Registry("bed state lacks FACING".into()))?;
    let facing = match facing {
        "north" => Direction::North,
        "south" => Direction::South,
        "east" => Direction::East,
        "west" => Direction::West,
        _ => return Err(ExecError::Registry("bed has invalid facing".into())),
    };
    let partner_dir = if part == "foot" { facing } else { facing.opposite() };
    if dir != partner_dir {
        return Ok(state);
    }

    let block = env.state(state)?.block;
    let neighbour = env.state(nstate)?;
    if neighbour.block != block || prop(env, nstate, "part") == Some(part) {
        return Ok(if mutant("update-bed-keeps-missing-part") {
            state
        } else {
            env.air
        });
    }
    let occupied = bool_prop(env, nstate, "occupied", false);
    let occupied = if mutant("update-bed-ignores-neighbour-occupied") {
        false
    } else {
        occupied
    };
    shared::with_prop(env, state, "occupied", if occupied { "true" } else { "false" })
}

fn creaking_heart<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    if !mutant("update-creaking-heart-skips-tick") {
        let env = p.lv.env();
        let block = env.state(state)?.block;
        let registry_id = env.ir.blocks.blocks[block as usize].registry_id;
        p.lv.f.world.schedule_tick(TickKind::Block, registry_id, pos)?;
    }
    Ok(state)
}

/// `CampfireBlock.updateShape`: waterlogged campfires always schedule water; the block below controls
/// `signal_fire`, while updates on every other face preserve the existing state.
fn campfire<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    if bool_prop(env, state, "waterlogged", false) && !mutant("update-campfire-skips-water-tick") {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    if dir != Direction::Down {
        return Ok(state);
    }
    let hay = shared::block_name(env, nstate)? == "minecraft:hay_block";
    shared::with_prop(env, state, "signal_fire", if hay { "true" } else { "false" })
}

/// `ChestBlock.updateShape` schedules water before checking for a join or split.
fn chest<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    use crate::features::dir::Axis;

    waterlogged_tick(p, state, pos, false)?;
    if !dir.axis().is_horizontal() {
        return Ok(state);
    }

    let env = p.lv.env();
    let chest_type = |id| match prop(env, id, "type") {
        Some(kind @ ("single" | "left" | "right")) => Ok(kind),
        _ => Err(ExecError::Registry("chest has invalid TYPE".into())),
    };
    let kind = chest_type(state)?;
    let facing = prop(env, state, "facing");
    let facing_dir = match facing {
        Some("north") => Direction::North,
        Some("south") => Direction::South,
        Some("west") => Direction::West,
        Some("east") => Direction::East,
        _ => return Err(ExecError::Registry("chest has invalid FACING".into())),
    };
    let connected_dir = |kind| {
        if kind == "left" {
            facing_dir.clockwise(Axis::Y)
        } else {
            facing_dir.counter_clockwise(Axis::Y)
        }
    };
    let changes_type = if env.state(state)?.block == env.state(nstate)?.block {
        let neighbour_kind = chest_type(nstate)?;
        kind == "single"
            && neighbour_kind != "single"
            && facing == prop(env, nstate, "facing")
            && connected_dir(neighbour_kind) == dir.opposite()
    } else {
        kind != "single" && connected_dir(kind) == dir
    };

    if changes_type {
        // The edge pass would call WorldGenRegion.setBlock, which touches block entity data even
        // for a same-block state change. Only admit the no-write paths here.
        return Err(ExecError::Unsupported(
            "ChestBlock shape change needs a block entity write".into(),
        ));
    }
    Ok(state)
}

fn waterlogged_tick(p: &mut P<'_, impl BitRandom>, state: StateId, pos: BlockPos, skip_tick: bool) -> Res<()> {
    let env = p.lv.env();
    if bool_prop(env, state, "waterlogged", false) && !skip_tick {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    Ok(())
}

fn slab<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos, skip_tick: bool) -> Res<StateId> {
    waterlogged_tick(p, state, pos, skip_tick)?;
    Ok(state)
}

fn is_exception_for_connection(p: &P<'_, impl BitRandom>, state: StateId) -> Res<bool> {
    let env = p.lv.env();
    let info = env.state(state)?;
    let name = &env.ir.blocks.blocks[info.block as usize].name;
    let class = env
        .ir
        .state_behavior(u32::from(state))
        .map(|behavior| behavior.name.as_str())
        .unwrap_or("");
    let shulker = env
        .tag("minecraft:shulker_boxes")
        .map(|tag| tag.contains(info.block))
        .unwrap_or_else(|_| name.ends_with("_shulker_box"));
    Ok(class.ends_with("LeavesBlock")
        || shulker
        || matches!(
            name.as_str(),
            "minecraft:barrier"
                | "minecraft:carved_pumpkin"
                | "minecraft:jack_o_lantern"
                | "minecraft:melon"
                | "minecraft:pumpkin"
        ))
}

fn is_wall_block(env: &ExecEnv, block: u32) -> bool {
    env.tag("minecraft:walls")
        .map(|tag| tag.contains(block))
        .unwrap_or_else(|_| env.ir.blocks.blocks[block as usize].name.ends_with("_wall"))
}

fn iron_bars<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
    skip_tick: bool,
) -> Res<StateId> {
    waterlogged_tick(p, state, pos, skip_tick)?;
    if !dir.axis().is_horizontal() {
        return Ok(state);
    }

    let env = p.lv.env();
    let neighbour = env.state(nstate)?;
    let neighbour_class = env
        .ir
        .state_behavior(u32::from(nstate))
        .map(|behavior| behavior.name.as_str())
        .unwrap_or("");
    let bars_or_wall = neighbour_class == "IronBarsBlock"
        || (neighbour_class == "StainedGlassPaneBlock" && !mutant("update-pane-ignores-bars-class"))
        || is_wall_block(env, neighbour.block);
    let sturdy = face_sturdy(neighbour, dir.opposite(), SUPPORT_FULL);
    let connects = bars_or_wall || (!is_exception_for_connection(p, nstate)? && sturdy);
    let connects = connects && !mutant("update-iron-bars-never-connects");
    let property = direction_property(dir)?;
    shared::with_prop(env, state, property, if connects { "true" } else { "false" })
}

fn direction_property(dir: Direction) -> Res<&'static str> {
    match dir {
        Direction::North => Ok("north"),
        Direction::South => Ok("south"),
        Direction::West => Ok("west"),
        Direction::East => Ok("east"),
        _ => Err(ExecError::Config("horizontal direction required".into())),
    }
}

fn wall_connects<R: BitRandom>(p: &P<'_, R>, dir: Direction, nstate: StateId) -> Res<bool> {
    let env = p.lv.env();
    let neighbour = env.state(nstate)?;
    let class = env
        .ir
        .state_behavior(u32::from(nstate))
        .map(|behavior| behavior.name.as_str())
        .unwrap_or("");
    if is_wall_block(env, neighbour.block) {
        return Ok(true);
    }
    let bars =
        class == "IronBarsBlock" || (class == "StainedGlassPaneBlock" && !mutant("update-pane-ignores-bars-class"));
    let gate = class == "FenceGateBlock"
        && prop(env, nstate, "facing").is_some_and(|facing| {
            let gate_axis = matches!(facing, "east" | "west");
            let side_axis = dir.axis() == crate::features::dir::Axis::X;
            gate_axis != side_axis
        });
    let sturdy = face_sturdy(neighbour, dir.opposite(), SUPPORT_FULL);
    let exception = is_exception_for_connection(p, nstate)?;
    Ok(bars || gate || (!exception && sturdy))
}

fn wall<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    waterlogged_tick(p, state, pos, mutant("update-wall-skips-water-tick"))?;
    if dir == Direction::Down {
        return Ok(state);
    }
    let env = p.lv.env();
    let (north, east, south, west) = if dir == Direction::Up {
        (
            wall_side_connected(env, state, "north"),
            wall_side_connected(env, state, "east"),
            wall_side_connected(env, state, "south"),
            wall_side_connected(env, state, "west"),
        )
    } else {
        (
            if dir == Direction::North {
                wall_connects(p, dir, nstate)? && !mutant("update-wall-never-connects")
            } else {
                wall_side_connected(env, state, "north")
            },
            if dir == Direction::East {
                wall_connects(p, dir, nstate)? && !mutant("update-wall-never-connects")
            } else {
                wall_side_connected(env, state, "east")
            },
            if dir == Direction::South {
                wall_connects(p, dir, nstate)? && !mutant("update-wall-never-connects")
            } else {
                wall_side_connected(env, state, "south")
            },
            if dir == Direction::West {
                wall_connects(p, dir, nstate)? && !mutant("update-wall-never-connects")
            } else {
                wall_side_connected(env, state, "west")
            },
        )
    };
    let above = if dir == Direction::Up {
        nstate
    } else {
        p.lv.state_id(pos.above())?
    };
    let above_info = env.state(above)?;
    let above_block = &env.ir.blocks.blocks[above_info.block as usize];
    let above_is_wall = above_block.class_name == "WallBlock";
    // WallBlock tests the bottom collision face, not the support shape. Stacked walls are handled arm by arm below.
    let full_bottom = match above_block.class_name.as_str() {
        "WallBlock" | "AirBlock" | "LiquidBlock" | "TorchBlock" => Some(false),
        // In 26.3 only shulker boxes have dynamic shapes that bake as full cubes (no block entity in the bake).
        "ShulkerBoxBlock" => None,
        _ if above_info.flags & FULL_COLLISION_BLOCK != 0 => Some(true),
        "SnowLayerBlock" => match prop(env, above, "layers") {
            Some("1") => Some(false), // Collision is one layer shorter than the support shape.
            Some("2" | "3" | "4" | "5" | "6" | "7" | "8") => Some(true),
            _ => None,
        },
        "SlabBlock" => match prop(env, above, "type") {
            Some("top") => Some(false),
            Some("bottom" | "double") => Some(true),
            _ => None,
        },
        _ => None,
    }
    .ok_or_else(|| ExecError::Unsupported(format!("WALL_CAP_UNPROVEN: {} (state {above})", above_block.name)))?;
    let mut covers_post = full_bottom;
    let mut updated = state;
    for (property, connected) in [("north", north), ("east", east), ("south", south), ("west", west)] {
        // WallBlock tests the bottom collision face. Its LOW and TALL arms have the same footprint.
        // Each arm covers its own side test and the center test, while a post alone covers only the center.
        let upper_arm = above_is_wall && wall_side_connected(env, above, property);
        covers_post |= upper_arm;
        let side = if !connected {
            "none"
        } else if upper_arm || (full_bottom && !mutant("update-wall-sides-ignore-full-face")) {
            "tall"
        } else {
            "low"
        };
        updated = shared::with_prop(env, updated, property, side)?;
    }
    let upper_post = above_is_wall && bool_prop(env, above, "up", false);
    let raise_post = wall_should_raise_post(env, updated, above_info.block, upper_post, covers_post);
    let raise_post = raise_post && !mutant("update-wall-skips-post-update");
    shared::with_prop(env, updated, "up", if raise_post { "true" } else { "false" })
}

fn wall_side_connected(env: &ExecEnv, state: StateId, property: &str) -> bool {
    prop(env, state, property).is_some_and(|side| side != "none")
}

fn wall_should_raise_post(
    env: &ExecEnv,
    state: StateId,
    above_block: u32,
    upper_post: bool,
    covers_post: bool,
) -> bool {
    if upper_post {
        return true;
    }
    let north = prop(env, state, "north").unwrap_or("none");
    let south = prop(env, state, "south").unwrap_or("none");
    let east = prop(env, state, "east").unwrap_or("none");
    let west = prop(env, state, "west").unwrap_or("none");
    let all_none = [north, south, east, west].iter().all(|side| *side == "none");
    let opposite_sides_differ = (north == "none") != (south == "none") || (east == "none") != (west == "none");
    if all_none || (opposite_sides_differ && !mutant("update-wall-post-ignores-opposite-pair")) {
        return true;
    }
    if (north == "tall" && south == "tall") || (east == "tall" && west == "tall") {
        return false;
    }
    let override_post = env
        .tag("minecraft:wall_post_override")
        .is_ok_and(|tag| tag.contains(above_block));
    override_post || covers_post
}

fn snow_layer<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    let below_state = p.lv.state_id(pos.below())?;
    let below = env.state(below_state)?;
    let cannot = env.tag("minecraft:cannot_support_snow_layer")?.contains(below.block);
    let override_support = env.tag("minecraft:support_override_snow_layer")?.contains(below.block);
    let snow = below.block == env.state(state)?.block && prop(env, below_state, "layers") == Some("8");
    Ok(if !cannot && (override_support || collision_up_full(below) || snow) {
        state
    } else {
        env.air
    })
}

fn seagrass<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    let survives = crate::features::exec::veg::survive::can_survive(p.lv.f, state, pos)?;
    if survives {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
        Ok(state)
    } else {
        Ok(env.air)
    }
}

fn path<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, pos: BlockPos) -> Res<StateId> {
    if dir == Direction::Up {
        let above = p.lv.info(pos.above())?;
        let above_state = p.lv.state_id(pos.above())?;
        let above_class = p.lv.env().ir.blocks.blocks[p.lv.env().state(above_state)?.block as usize]
            .class_name
            .as_str();
        if above.solid() && above_class != "FenceGateBlock" {
            let block = p.lv.env().ir.blocks.blocks[p.lv.env().state(state)?.block as usize].registry_id;
            p.lv.f.world.schedule_tick(TickKind::Block, block, pos)?;
        }
    }
    Ok(state)
}

fn fence<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    _npos: BlockPos,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    if bool_prop(env, state, "waterlogged", false) {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    if !matches!(
        dir,
        Direction::North | Direction::South | Direction::East | Direction::West
    ) {
        return Ok(state);
    }
    let ninfo = env.state(nstate)?;
    let neighbor_class = env
        .ir
        .blocks
        .blocks
        .get(ninfo.block as usize)
        .map(|b| b.class_name.as_str())
        .unwrap_or("");
    let self_block = env.state(state)?.block;
    let block_name = |block: u32| {
        env.ir
            .blocks
            .blocks
            .get(block as usize)
            .map(|b| b.name.as_str())
            .unwrap_or("")
    };
    let fence_tag = env.tag("minecraft:fences").ok();
    let wooden_fence_tag = env.tag("minecraft:wooden_fences").ok();
    let is_fence = fence_tag.map_or(neighbor_class == "FenceBlock", |tag| tag.contains(ninfo.block));
    let is_wood_fence = |block: u32| {
        let name = block_name(block);
        let tagged = wooden_fence_tag
            .map(|tag| tag.contains(block))
            .unwrap_or_else(|| WOODEN_FENCE_BLOCKS.contains(&name));
        tagged && !(mutant("update-fence-crimson-class") && name == "minecraft:crimson_fence")
    };
    let self_wood = is_wood_fence(self_block);
    let neighbor_wood = is_wood_fence(ninfo.block);
    let same_wood = self_wood == neighbor_wood;
    let is_gate = neighbor_class == "FenceGateBlock";
    let gate_axis_ok = is_gate
        && prop(env, nstate, "facing").is_some_and(|f| {
            let gate_axis_x = matches!(f, "east" | "west");
            let side_axis_x = matches!(dir, Direction::North | Direction::South);
            gate_axis_x == side_axis_x
        });
    let neighbor_name = block_name(ninfo.block);
    let shulker_box = env
        .tag("minecraft:shulker_boxes")
        .map(|tag| tag.contains(ninfo.block))
        .unwrap_or_else(|_| SHULKER_BOX_BLOCKS.contains(&neighbor_name));
    let exception = p.lv.sh.leaves.contains(ninfo.block)
        || (shulker_box && !mutant("update-fence-shulker-exception"))
        || [
            "minecraft:barrier",
            "minecraft:carved_pumpkin",
            "minecraft:jack_o_lantern",
            "minecraft:melon",
            "minecraft:pumpkin",
        ]
        .iter()
        .any(|name| env.block_index(name).ok() == Some(ninfo.block));
    let connects =
        (!exception && face_sturdy(ninfo, dir.opposite(), SUPPORT_FULL)) || (is_fence && same_wood) || gate_axis_ok;
    let property = match dir {
        Direction::North => "north",
        Direction::South => "south",
        Direction::East => "east",
        Direction::West => "west",
        _ => unreachable!(),
    };
    shared::with_prop(env, state, property, if connects { "true" } else { "false" })
}

fn stair<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    if bool_prop(env, state, "waterlogged", false) {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    if !matches!(
        dir,
        Direction::North | Direction::South | Direction::East | Direction::West
    ) {
        return Ok(state);
    }
    let facing = prop(env, state, "facing").unwrap_or("north");
    let half = prop(env, state, "half").unwrap_or("bottom");
    let relative = |base: BlockPos, d: &str| -> BlockPos {
        match d {
            "north" => base.relative(Direction::North),
            "south" => base.relative(Direction::South),
            "east" => base.relative(Direction::East),
            _ => base.relative(Direction::West),
        }
    };
    let opposite = match facing {
        "north" => "south",
        "south" => "north",
        "east" => "west",
        _ => "east",
    };
    let counter = match facing {
        "north" => "west",
        "south" => "east",
        "east" => "north",
        _ => "south",
    };
    let is_stair_same = |s: StateId| -> bool {
        let i = env.state(s).ok();
        i.is_some_and(|i| {
            matches!(
                env.ir
                    .blocks
                    .blocks
                    .get(i.block as usize)
                    .map(|b| b.class_name.as_str()),
                Some("StairBlock" | "WeatheringCopperStairBlock")
            ) && prop(env, s, "half") == Some(half)
        })
    };
    let behind = p.lv.state_id(relative(pos, facing))?;
    let front = p.lv.state_id(relative(pos, opposite))?;
    let shape = if is_stair_same(behind) {
        let bf = prop(env, behind, "facing").unwrap_or("north");
        if bf != facing
            && matches!(
                (bf, facing),
                ("north" | "south", "east" | "west") | ("east" | "west", "north" | "south")
            )
        {
            let bf_opposite = match bf {
                "north" => "south",
                "south" => "north",
                "east" => "west",
                _ => "east",
            };
            let side = relative(pos, bf_opposite);
            let si = p.lv.state_id(side)?;
            if !is_stair_same(si) || prop(env, si, "facing") != Some(facing) {
                if bf == counter {
                    "outer_left"
                } else {
                    "outer_right"
                }
            } else {
                "straight"
            }
        } else {
            "straight"
        }
    } else if is_stair_same(front) {
        let ff = prop(env, front, "facing").unwrap_or("north");
        if ff != facing
            && matches!(
                (ff, facing),
                ("north" | "south", "east" | "west") | ("east" | "west", "north" | "south")
            )
        {
            let side = relative(pos, ff);
            let si = p.lv.state_id(side)?;
            if !is_stair_same(si) || prop(env, si, "facing") != Some(facing) {
                if ff == counter {
                    "inner_left"
                } else {
                    "inner_right"
                }
            } else {
                "straight"
            }
        } else {
            "straight"
        }
    } else {
        "straight"
    };
    shared::with_prop(env, state, "shape", shape)
}

fn wall_torch<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    _pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    let facing = match prop(env, state, "facing") {
        Some("north") => Direction::North,
        Some("south") => Direction::South,
        Some("east") => Direction::East,
        Some("west") => Direction::West,
        _ => return Err(ExecError::Config("wall torch without facing".into())),
    };
    Ok(
        if dir.opposite() == facing && !face_sturdy(env.state(nstate)?, facing, SUPPORT_FULL) {
            env.air
        } else {
            state
        },
    )
}

/// `HangingMossBlock.updateShape`: unsupported moss remains until its scheduled block tick, while `tip` follows the
/// block directly below. `canStayAtPosition` accepts a full attachment face above or another moss block above.
fn hanging_moss<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    let above = p.lv.info(pos.above())?;
    let moss_block = env.state(state)?.block;
    if !can_attach_face(above, Direction::Up) && above.block != moss_block {
        let block = env.ir.blocks.blocks[moss_block as usize].registry_id;
        p.lv.f.world.schedule_tick(TickKind::Block, block, pos)?;
    }
    let tip = p.lv.info(pos.below())?.block != moss_block;
    shared::with_prop(env, state, "tip", if tip { "true" } else { "false" })
}

/// `MossyCarpetBlock.updateShape`: unsupported carpet becomes air; otherwise recompute each horizontal side using
/// `getUpdatedState`, including the tall side formed by a matching topper and the lower-side break from a missing base.
fn mossy_carpet<R: BitRandom>(p: &mut P<'_, R>, state: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    let block = env.state(state)?.block;
    let below_state = p.lv.state_id(pos.below())?;
    let below = env.state(below_state)?;
    let base = bool_prop(env, state, "bottom", false);
    let survives = if base {
        !below.is_air()
    } else {
        below.block == block && bool_prop(env, below_state, "bottom", false)
    };
    if !survives {
        return Ok(env.air);
    }

    let above_state = p.lv.state_id(pos.above())?;
    let above = env.state(above_state)?;
    let mut result = state;
    for (dir, property) in [
        (Direction::North, "north"),
        (Direction::East, "east"),
        (Direction::South, "south"),
        (Direction::West, "west"),
    ] {
        let neighbour = p.lv.info(pos.relative(dir))?;
        let mut side = if can_attach_face(neighbour, dir.opposite()) {
            if base {
                "low"
            } else {
                prop(env, state, property).unwrap_or("none")
            }
        } else {
            "none"
        };
        if side == "low"
            && above.block == block
            && prop(env, above_state, property).is_some_and(|v| v != "none")
            && !bool_prop(env, above_state, "bottom", false)
        {
            side = "tall";
        }
        if side == "low" && !base {
            let below_side = prop(env, below_state, property).unwrap_or("none");
            if below.block == block && below_side == "none" {
                side = "none";
            }
        }
        result = shared::with_prop(env, result, property, side)?;
    }
    let has_faces = base
        || ["north", "east", "south", "west"]
            .iter()
            .any(|property| prop(env, result, property).is_some_and(|v| v != "none"));
    Ok(if has_faces { result } else { env.air })
}

/// `DoublePlantBlock.updateShape` (also `TallFlowerBlock` and `TallSeagrassBlock`, which only change `canSurvive`):
/// a vertical neighbour on the side of the other half that is not this block's other half turns the state into air;
/// otherwise a LOWER half losing its support below is air, and `VegetationBlock.updateShape` keeps the state only if
/// the class's `canSurvive` holds. The UPPER half survives on its own LOWER half below, not on `#supports_vegetation`.
fn double_plant<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    let half = prop(env, state, "half").ok_or_else(|| ExecError::Registry("double plant without a half".into()))?;
    let lower = half == "lower";
    let vertical = matches!(dir, Direction::Up | Direction::Down);
    let neighbour_is_other_half =
        env.state(nstate)?.block == env.state(state)?.block && prop(env, nstate, "half") != Some(half);
    if vertical && lower == (dir == Direction::Up) && !neighbour_is_other_half {
        return Ok(env.air);
    }
    let survives = if mutant("update-double-plant-upper-on-tag") {
        let below = p.lv.info(pos.below())?;
        env.tag("minecraft:supports_vegetation")?.contains(below.block)
    } else {
        crate::features::exec::veg::survive::can_survive(p.lv.f, state, pos)?
    };
    Ok(if survives { state } else { env.air })
}

/// `SnowyBlock.updateShape`: the `snowy` property follows a snow block above.
fn snowy<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, nstate: StateId) -> Res<StateId> {
    if dir != Direction::Up && !mutant("update-snowy-direction") {
        return Ok(state);
    }
    let env = p.lv.env();
    let snow = env.tag("minecraft:snow")?.contains(env.state(nstate)?.block);
    shared::with_prop(env, state, "snowy", if snow { "true" } else { "false" })
}

/// `LiquidBlock.updateShape`: a fluid tick when this or the neighbouring state holds a source.
fn liquid<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    let (info, ninfo) = (env.state(state)?, env.state(nstate)?);
    let source = |fluid: u8| {
        fluid != 0
            && env
                .fluid_names()
                .get(usize::from(fluid) - 1)
                .is_some_and(|n| n == "minecraft:water" || n == "minecraft:lava")
    };
    if source(info.fluid) || source(ninfo.fluid) {
        let name = env
            .fluid_names()
            .get(usize::from(info.fluid).wrapping_sub(1))
            .ok_or_else(|| ExecError::Registry("fluid of a liquid block".into()))?;
        let id = match name.as_str() {
            "minecraft:flowing_water" => 1,
            "minecraft:water" => FLUID_ID_WATER,
            "minecraft:flowing_lava" => 3,
            "minecraft:lava" => FLUID_ID_LAVA,
            other => return Err(ExecError::Unsupported(format!("fluid {other}"))),
        };
        p.lv.f.world.schedule_tick(TickKind::Fluid, id, pos)?;
    }
    if dir == Direction::Down
        && env
            .fluid_names()
            .get(usize::from(info.fluid).wrapping_sub(1))
            .is_some_and(|n| n == "minecraft:water")
    {
        // a bubble column below a full water source: only soul sand and magma start one
        let name = shared::block_name(env, nstate)?;
        if name == "minecraft:soul_sand" || name == "minecraft:magma_block" {
            return Err(ExecError::Unsupported("bubble column scheduling".into()));
        }
    }
    Ok(state)
}

/// `MultifaceBlock.updateShape`, inherited by sculk veins and glow lichen: schedule water first, then remove only
/// the updated face if its neighbour no longer supports it. An empty state becomes air, including when waterlogged.
fn multiface<R: BitRandom>(
    p: &mut P<'_, R>,
    state: StateId,
    dir: Direction,
    nstate: StateId,
    pos: BlockPos,
) -> Res<StateId> {
    let env = p.lv.env();
    if bool_prop(env, state, "waterlogged", false) && !mutant("update-multiface-water-tick-dropped") {
        p.lv.f.world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    let faces = &crate::features::exec::sculk_ids::FACE_PROPERTY;
    let has_any = |s| faces.iter().any(|face| bool_prop(env, s, face, false));
    if !has_any(state) && !mutant("update-multiface-empty-kept") {
        return Ok(env.air);
    }
    let face = faces[dir as usize];
    let support_face = if mutant("update-multiface-support-face-reversed") {
        dir
    } else {
        dir.opposite()
    };
    if bool_prop(env, state, face, false)
        && !can_attach_face(env.state(nstate)?, support_face)
        && !mutant("update-multiface-face-kept")
    {
        let removed = shared::with_prop(env, state, face, "false")?;
        return Ok(if has_any(removed) || mutant("update-multiface-last-face-kept") {
            removed
        } else {
            env.air
        });
    }
    Ok(state)
}

/// `VineBlock.updateShape`: faces without support are dropped; no face left means air.
fn vine<R: BitRandom>(p: &mut P<'_, R>, state: StateId, dir: Direction, pos: BlockPos) -> Res<StateId> {
    if dir == Direction::Down {
        return Ok(state);
    }
    let env = p.lv.env();
    let vine_block = p.cfg.sh.vine;
    let face_of = |d: Direction| -> &'static str {
        match d {
            Direction::North => "north",
            Direction::South => "south",
            Direction::East => "east",
            Direction::West => "west",
            _ => "up",
        }
    };
    let acceptable = |at: BlockPos, d: Direction| -> Res<bool> {
        // VineBlock.isAcceptableNeighbour -> MultifaceBlock.canAttachTo(level, d, at, state): face `d.opposite()` of the
        // block at `at` is full (support or collision shape; the image's FULL sturdy bit or a full collision cube)
        let info = p.lv.info(at)?;
        Ok(info.face_sturdy_full(d.opposite() as usize)
            || info.flags & crate::features::blocks::state_flags::FULL_COLLISION_BLOCK != 0)
    };
    // getUpdatedState
    let mut s = state;
    let above = pos.above();
    if bool_prop(env, s, "up", false) {
        let up = acceptable(above, Direction::Down)?;
        s = shared::with_prop(env, s, "up", if up { "true" } else { "false" })?;
    }
    let mut above_state: Option<StateId> = None;
    for d in [Direction::North, Direction::East, Direction::South, Direction::West] {
        let name = face_of(d);
        if bool_prop(env, s, name, false) {
            // canSupportAtFace
            let mut supported = acceptable(pos.relative(d), d)?;
            if !supported && !mutant("update-vine-above-support") {
                let a = match above_state {
                    Some(a) => a,
                    None => {
                        let a = p.lv.state_id(above)?;
                        above_state = Some(a);
                        a
                    }
                };
                supported = env.state(a)?.block == vine_block && bool_prop(env, a, name, false);
            }
            s = shared::with_prop(env, s, name, if supported { "true" } else { "false" })?;
        }
    }
    let faces = ["up", "north", "east", "south", "west"]
        .iter()
        .filter(|n| bool_prop(env, s, n, false))
        .count();
    if faces == 0 && !mutant("update-vine-empty-is-air") {
        return Ok(env.air);
    }
    Ok(s)
}

/// `LeavesBlock.updateShape`.
fn leaves<R: BitRandom>(p: &mut P<'_, R>, state: StateId, nstate: StateId, pos: BlockPos) -> Res<StateId> {
    let env = p.lv.env();
    let world = p.lv.f.world;
    if bool_prop(env, state, "waterlogged", false) && !mutant("update-leaves-water-tick") {
        world.schedule_tick(TickKind::Fluid, FLUID_ID_WATER, pos)?;
    }
    let neighbour_distance = p
        .optional_distance_at(nstate)?
        .unwrap_or(if mutant("update-leaves-default-distance") { 0 } else { 7 });
    let distance = neighbour_distance + 1;
    let own: i32 = prop(env, state, "distance")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| ExecError::Registry("leaves without a distance".into()))?;
    if distance != 1 || (own != distance && !mutant("update-leaves-block-tick")) {
        let info = env.state(state)?;
        let block = env
            .ir
            .blocks
            .blocks
            .get(info.block as usize)
            .ok_or_else(|| ExecError::Registry("block index".into()))?;
        world.schedule_tick(TickKind::Block, block.registry_id, pos)?;
    }
    Ok(state)
}
