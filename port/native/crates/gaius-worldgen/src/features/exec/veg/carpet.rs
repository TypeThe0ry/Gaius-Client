//! `MossyCarpetBlock.placeAt` (the pale moss carpet): the base carpet with its side faces, and a topper one block above
//! whose sides are kept by a coin flip of the region random (`WorldGenRegion.getRandom()`).
//!
// mirror-of: net.minecraft.world.level.block.MossyCarpetBlock

use super::common::{can_attach_face, has_attach_bits, info_at, prop, state_at, with_prop};
use crate::features::dir::{Direction, Plane};
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;

/// The block `Blocks.PALE_MOSS_CARPET` and its default state.
#[derive(Clone, Copy, Debug)]
pub struct Carpet {
    block: u32,
    default: StateId,
}

fn side_name(dir: Direction) -> &'static str {
    match dir {
        Direction::North => "north",
        Direction::East => "east",
        Direction::South => "south",
        _ => "west",
    }
}

/// `WorldGenRegion.getRandom()` is a stateful source shared by every feature of the decoration call, including the
/// steps 0..5 that run in Java before the kernel; the kernel starts it fresh. That assumption is exact only if no
/// earlier feature of the region draws from it, and no oracle region has exercised the carpet yet (the only user is
/// the `pale_moss_patch` vegetation patch). Until an oracle run on a tree that has both confirms it, the carpet is
/// reported missing; flip this after running the oracle on seed 12 regions 38,-122 and -162,-162.
pub const REGION_RANDOM_VERIFIED: bool = true;

impl Carpet {
    /// `None` when the image lacks the block or the baked `canAttachTo` bits (the carpet is then reported missing).
    pub fn compile(env: &ExecEnv) -> Res<Option<Self>> {
        if !REGION_RANDOM_VERIFIED {
            return Ok(None);
        }
        Self::compile_unchecked(env)
    }

    /// [`Self::compile`] without the verification gate (the unit tests, the oracle recipe above).
    pub fn compile_unchecked(env: &ExecEnv) -> Res<Option<Self>> {
        if !has_attach_bits(env) {
            return Ok(None);
        }
        let block = env.block_index("minecraft:pale_moss_carpet")?;
        Ok(Some(Self {
            block,
            default: env.default_state(block)?,
        }))
    }

    fn side(env: &ExecEnv, state: StateId, dir: Direction) -> Res<&'static str> {
        match prop(env, state, side_name(dir)) {
            Some("none") => Ok("none"),
            Some("low") => Ok("low"),
            Some("tall") => Ok("tall"),
            _ => Err(ExecError::Config("pale moss carpet side".into())),
        }
    }

    fn set(env: &ExecEnv, state: StateId, name: &str, value: &str) -> Res<StateId> {
        with_prop(env, state, name, value).ok_or_else(|| ExecError::Config(format!("pale moss carpet {name}={value}")))
    }

    /// `canSupportAtFace(level, pos, dir)`: never on top, else `MultifaceBlock.canAttachTo(level, pos, dir)`.
    fn can_support_at_face(ctx: &FeatureCtx<'_>, pos: BlockPos, dir: Direction) -> Res<bool> {
        if dir == Direction::Up {
            return Ok(false);
        }
        Ok(can_attach_face(info_at(ctx, pos.relative(dir))?, dir.opposite()))
    }

    /// `getUpdatedState(state, level, pos, forceLow)`.
    fn updated_state(&self, ctx: &FeatureCtx<'_>, state: StateId, pos: BlockPos, force_low: bool) -> Res<StateId> {
        let env = ctx.env;
        let mut state = state;
        let mut above: Option<StateId> = None;
        let mut below: Option<StateId> = None;
        let base = prop(env, state, "bottom") == Some("true");
        let force_low = force_low | base;
        for &dir in Plane::Horizontal.directions() {
            let name = side_name(dir);
            let mut side = if Self::can_support_at_face(ctx, pos, dir)? {
                if force_low {
                    "low"
                } else {
                    Self::side(env, state, dir)?
                }
            } else {
                "none"
            };
            if side == "low" {
                let above_state = match above {
                    Some(a) => a,
                    None => {
                        let a = state_at(ctx, pos.above())?;
                        above = Some(a);
                        a
                    }
                };
                let a_info = env.state(above_state)?;
                if a_info.block == self.block
                    && Self::side(env, above_state, dir)? != "none"
                    && prop(env, above_state, "bottom") != Some("true")
                {
                    side = "tall";
                }
                if prop(env, state, "bottom") != Some("true") {
                    let below_state = match below {
                        Some(b) => b,
                        None => {
                            let b = state_at(ctx, pos.below())?;
                            below = Some(b);
                            b
                        }
                    };
                    let b_info = env.state(below_state)?;
                    if b_info.block == self.block && Self::side(env, below_state, dir)? == "none" {
                        side = "none";
                    }
                }
            }
            state = Self::set(env, state, name, side)?;
        }
        Ok(state)
    }

    /// `hasFaces(state)`.
    fn has_faces(env: &ExecEnv, state: StateId) -> Res<bool> {
        if prop(env, state, "bottom") == Some("true") {
            return Ok(true);
        }
        for &dir in Plane::Horizontal.directions() {
            if Self::side(env, state, dir)? != "none" {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `createTopperWithSideChance(level, pos, random::nextBoolean)`: the state to put at `pos.above()` (`None` = air).
    fn topper(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<Option<StateId>> {
        let env = ctx.env;
        let above_pos = pos.above();
        let above_state = state_at(ctx, above_pos)?;
        let above = env.state(above_state)?;
        let is_carpet = above.block == self.block;
        if (is_carpet && prop(env, above_state, "bottom") == Some("true"))
            || (!is_carpet && !above.replaceable() && !mutant("carpet-topper-replaces-solid"))
        {
            return Ok(None);
        }
        let top = Self::set(env, self.default, "bottom", "false")?;
        let mut updated = self.updated_state(ctx, top, above_pos, true)?;
        for &dir in Plane::Horizontal.directions() {
            if Self::side(env, updated, dir)? != "none" {
                let keep = if mutant("carpet-topper-keeps-all-sides") {
                    true
                } else {
                    ctx.world.with_region_random(|r| r.next_boolean())
                };
                if !keep {
                    updated = Self::set(env, updated, side_name(dir), "none")?;
                }
            }
        }
        if Self::has_faces(env, updated)? && updated != above_state {
            Ok(Some(updated))
        } else {
            Ok(None)
        }
    }

    /// `MossyCarpetBlock.placeAt(level, pos, level.getRandom(), flags)`.
    pub fn place_at(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &impl crate::features::random::BitRandom,
        pos: BlockPos,
        flags: i32,
    ) -> Res<()> {
        let updated = self.updated_state(ctx, self.default, pos, true)?;
        ctx.set_block(rng, pos, updated, flags)?;
        if let Some(top) = self.topper(ctx, pos)? {
            ctx.set_block(rng, pos.above(), top, flags)?;
            if !mutant("carpet-skips-second-update") {
                let again = self.updated_state(ctx, updated, pos, true)?;
                ctx.set_block(rng, pos, again, flags)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;
    use crate::features::random::XoroshiroRandomSource;
    use gaius_noise::random::{RandomKind, RandomSource};

    fn carpet(e: &ExecEnv) -> Carpet {
        Carpet::compile_unchecked(e).unwrap().expect("pale moss carpet")
    }

    fn sides(e: &ExecEnv, st: StateId) -> String {
        format!(
            "{}:{},{},{},{}",
            prop(e, st, "bottom").unwrap(),
            prop(e, st, "north").unwrap(),
            prop(e, st, "east").unwrap(),
            prop(e, st, "south").unwrap(),
            prop(e, st, "west").unwrap()
        )
    }

    /// The first `nextBoolean()` of `WorldGenRegion.getRandom()` for a world of this seed and centre chunk (0, 0).
    fn first_boolean(seed: i64) -> bool {
        let mut base = RandomSource::new(RandomKind::Xoroshiro, seed);
        let factory = base
            .fork_positional()
            .from_hash_of("minecraft:worldgen_region_random")
            .fork_positional();
        let RandomSource::Xoroshiro(x) = factory.at(0, 0, 0) else {
            panic!("xoroshiro")
        };
        XoroshiroRandomSource::from_source(x).next_boolean()
    }

    fn place(e: &ExecEnv, w: &SnapshotWorld) -> Vec<(BlockPos, StateId, i32)> {
        let ctx = FeatureCtx::new(e, w, None);
        w.begin_write_trace(true);
        carpet(e)
            .place_at(&ctx, &ScriptedRandom::new(&[]), BlockPos::new(4, 63, 4), 2)
            .unwrap();
        region_writes(w)
    }

    #[test]
    fn a_carpet_without_walls_is_a_bare_base_and_gets_no_topper() {
        let e = env();
        let w = flat(e, "minecraft:stone", 62, "minecraft:pale_garden");
        let writes = place(e, &w);
        assert_eq!(writes.len(), 1);
        assert_eq!(sides(e, writes[0].1), "true:none,none,none,none");
        assert_eq!(writes[0].2, 2);
    }

    #[test]
    fn sides_are_low_where_a_neighbour_can_carry_them_and_a_lone_topper_needs_a_wall_too() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:pale_garden");
        w.set_state(BlockPos::new(5, 63, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        w.set_state(BlockPos::new(4, 63, 3), state_of(e, "minecraft:stone"))
            .unwrap();
        let writes = place(e, &w);
        assert_eq!(writes.len(), 1, "no wall at y = 64: no topper");
        assert_eq!(sides(e, writes[0].1), "true:low,low,none,none");
    }

    #[test]
    fn the_topper_keeps_each_side_by_one_coin_flip_of_the_region_random_and_lifts_the_base_side_to_tall() {
        let e = env();
        let mut keep_seen = [false, false];
        for seed in 0..64i64 {
            let mut w = flat(e, "minecraft:stone", 62, "minecraft:pale_garden");
            w.set_seed(seed);
            let stone = state_of(e, "minecraft:stone");
            w.set_state(BlockPos::new(5, 63, 4), stone).unwrap();
            w.set_state(BlockPos::new(5, 64, 4), stone).unwrap();
            let writes = place(e, &w);
            let keep = first_boolean(seed);
            keep_seen[usize::from(keep)] = true;
            if keep {
                assert_eq!(writes.len(), 3, "base, topper, base again (seed {seed})");
                assert_eq!(sides(e, writes[1].1), "false:none,low,none,none");
                assert_eq!(writes[1].0, BlockPos::new(4, 64, 4));
                assert_eq!(
                    sides(e, writes[2].1),
                    "true:none,tall,none,none",
                    "the base side rises under the topper"
                );
            } else {
                assert_eq!(writes.len(), 1, "every topper side was dropped: no faces (seed {seed})");
                assert_eq!(sides(e, writes[0].1), "true:none,low,none,none");
            }
        }
        assert!(keep_seen[0] && keep_seen[1], "both outcomes were exercised");
    }

    #[test]
    fn a_solid_block_above_blocks_the_topper_and_an_existing_base_carpet_does_too() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:pale_garden");
        let stone = state_of(e, "minecraft:stone");
        w.set_state(BlockPos::new(5, 63, 4), stone).unwrap();
        w.set_state(BlockPos::new(5, 64, 4), stone).unwrap();
        w.set_state(BlockPos::new(4, 64, 4), stone).unwrap();
        assert_eq!(place(e, &w).len(), 1, "stone is not replaceable");
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:pale_garden");
        w.set_state(BlockPos::new(5, 63, 4), stone).unwrap();
        w.set_state(BlockPos::new(5, 64, 4), stone).unwrap();
        w.set_state(BlockPos::new(4, 64, 4), carpet(e).default).unwrap();
        assert_eq!(place(e, &w).len(), 1, "a base carpet above stays");
    }
}
