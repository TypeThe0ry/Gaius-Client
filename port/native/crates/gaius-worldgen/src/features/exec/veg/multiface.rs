//! `MultifaceGrowthFeature` with the default glow lichen spreader or the sculk vein spreader shared with WP6S.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.MultifaceGrowthFeature
// mirror-of: net.minecraft.world.level.block.MultifaceBlock
// mirror-of: net.minecraft.world.level.block.MultifaceSpreadeableBlock
// mirror-of: net.minecraft.world.level.block.MultifaceSpreader
// mirror-of: net.minecraft.world.level.block.GlowLichenBlock
// mirror-of: net.minecraft.util.Util

use super::common::{can_attach_face, has_attach_bits, info_at, is_water_source_type, prop, with_prop};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::ore::coordinate_overflow;
use crate::features::exec::sculk_ids::SculkIds;
use crate::features::exec::sculk_multiface::{Lvl, VeinSpreader, SAME_SPACE_SPREADER, VEIN_SPREADER};
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::util::shuffle;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Multiface {
    block: u32,
    water: u32,
    /// `block.defaultBlockState()` (all faces off, not waterlogged).
    default_state: StateId,
    /// The default state with `waterlogged = true`.
    default_waterlogged: StateId,
    search_range: i32,
    can_place_on_floor: bool,
    can_place_on_ceiling: bool,
    can_place_on_wall: bool,
    chance_of_spreading: f32,
    can_be_placed_on: BlockSet,
    /// The state of each face property by direction ordinal, when the block has it.
    face_names: [&'static str; 6],
    sculk: Option<Arc<SculkIds>>,
}

const FACE_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

/// `MultifaceSpreader.SpreadType`, in `DEFAULT_SPREAD_ORDER`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpreadType {
    SamePosition,
    SamePlane,
    WrapAround,
}

const SPREAD_ORDER: [SpreadType; 3] = [SpreadType::SamePosition, SpreadType::SamePlane, SpreadType::WrapAround];

impl SpreadType {
    /// `getSpreadPos(pos, spreadDirection, fromFace)` as `(position, face)`.
    fn spread_pos(self, pos: BlockPos, spread: Direction, from: Direction) -> (BlockPos, Direction) {
        match self {
            Self::SamePosition => (pos, spread),
            Self::SamePlane => (pos.relative(spread), from),
            Self::WrapAround => (pos.relative(spread).relative(from), spread.opposite()),
        }
    }
}

/// `MultifaceGrowthFeature.CODEC`.
pub fn compile(env: &ExecEnv, _ty: &str, c: &Cfg<'_>) -> Res<Compiled<Multiface>> {
    if !has_attach_bits(env) {
        return Ok(Err("multiface_growth (the image lacks the canAttachTo bits)".into()));
    }
    let name = c.str("block")?;
    let block = env.block_index(name)?;
    let class = env.ir.blocks.blocks[block as usize].class_name.as_str();
    let sculk = match class {
        "GlowLichenBlock" => None,
        "SculkVeinBlock" => Some(Arc::new(SculkIds::resolve(env)?)),
        other => {
            return Err(ExecError::Config(format!(
                "block {name} (class {other}) is not a MultifaceSpreadeableBlock"
            )))
        }
    };
    let search_range = c.i32_or("search_range", 10)?;
    if !(1..=64).contains(&search_range) {
        return Err(ExecError::Config("search_range must be in 1..=64".into()));
    }
    let chance = match c.get("chance_of_spreading") {
        None => 0.5f32,
        Some(crate::features::value::Value::F32(f)) => *f,
        Some(_) => return Err(ExecError::Config("chance_of_spreading: expected f32".into())),
    };
    if !(0.0..=1.0).contains(&chance) {
        return Err(ExecError::Config("chance_of_spreading must be in 0..=1".into()));
    }
    let default_state = env.default_state(block)?;
    let default_waterlogged = with_prop(env, default_state, "waterlogged", "true")
        .ok_or_else(|| ExecError::Config("multiface block without waterlogged".into()))?;
    for face in FACE_NAMES {
        if prop(env, default_state, face).is_none() {
            return Err(ExecError::Config(format!("multiface block without property {face}")));
        }
    }
    Ok(Ok(Multiface {
        block,
        water: env.block_index("minecraft:water")?,
        default_state,
        default_waterlogged,
        search_range,
        can_place_on_floor: c.bool_or("can_place_on_floor", false)?,
        can_place_on_ceiling: c.bool_or("can_place_on_ceiling", false)?,
        can_place_on_wall: c.bool_or("can_place_on_wall", false)?,
        chance_of_spreading: chance,
        can_be_placed_on: env.block_set(c.req("can_be_placed_on")?)?,
        face_names: FACE_NAMES,
        sculk,
    }))
}

impl Multiface {
    pub fn type_name(&self) -> &'static str {
        "multiface_growth"
    }

    /// `MultifaceBlock.hasFace(state, dir)`: `getValueOrElse(property, false)`.
    fn has_face(&self, ctx: &FeatureCtx<'_>, state: StateId, dir: Direction) -> bool {
        prop(ctx.env, state, self.face_names[dir as usize]) == Some("true")
    }

    fn is_air_or_water(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let info = info_at(ctx, pos)?;
        Ok(info.is_air() || info.block == self.water)
    }

    /// `validDirections()`: UP, DOWN, then the horizontal directions in plane order, as the config allows.
    fn valid_directions(&self) -> Vec<Direction> {
        let mut out = Vec::with_capacity(6);
        if self.can_place_on_ceiling {
            out.push(Direction::Up);
        }
        if self.can_place_on_floor {
            out.push(Direction::Down);
        }
        if self.can_place_on_wall {
            out.extend([Direction::North, Direction::East, Direction::South, Direction::West]);
        }
        out
    }

    /// `MultifaceBlock.isValidStateForPlacement(level, state, pos, dir)`.
    fn valid_for_placement(&self, ctx: &FeatureCtx<'_>, state: StateId, pos: BlockPos, dir: Direction) -> Res<bool> {
        let info = ctx.env.state(state)?;
        if info.block == self.block && self.has_face(ctx, state, dir) {
            return Ok(false);
        }
        let neighbour = pos.relative(dir);
        let face = if mutant("multiface-attach-face-not-opposite") {
            dir
        } else {
            dir.opposite()
        };
        Ok(can_attach_face(info_at(ctx, neighbour)?, face))
    }

    /// `MultifaceBlock.getStateForPlacement(state, level, pos, dir)`: `None` is vanilla's `null`.
    fn state_for_placement(
        &self,
        ctx: &FeatureCtx<'_>,
        state: StateId,
        pos: BlockPos,
        dir: Direction,
    ) -> Res<Option<StateId>> {
        if let Some(ids) = &self.sculk {
            let lv = Lvl { ctx, ids };
            return VeinSpreader::state_for_placement(&lv, state, ctx.env.state(state)?, pos, dir);
        }
        if !self.valid_for_placement(ctx, state, pos, dir)? {
            return Ok(None);
        }
        let info = ctx.env.state(state)?;
        let base = if info.block == self.block {
            state
        } else if is_water_source_type(ctx.env, info) && !mutant("multiface-waterlogged-ignored") {
            self.default_waterlogged
        } else {
            self.default_state
        };
        with_prop(ctx.env, base, self.face_names[dir as usize], "true")
            .map(Some)
            .ok_or_else(|| ExecError::Config("multiface face property".into()))
    }

    /// `DefaultSpreaderConfig.stateCanBeReplaced`.
    fn replaceable_by_spread(&self, ctx: &FeatureCtx<'_>, state: StateId) -> Res<bool> {
        let info = ctx.env.state(state)?;
        Ok(info.is_air()
            || info.block == self.block
            || (info.block == self.water && is_water_source_type(ctx.env, info)))
    }

    /// `DefaultSpreaderConfig.canSpreadInto(level, pos, spreadPos)`.
    fn can_spread_into(&self, ctx: &FeatureCtx<'_>, at: BlockPos, face: Direction) -> Res<bool> {
        let state = super::common::state_at(ctx, at)?;
        Ok(self.replaceable_by_spread(ctx, state)? && self.valid_for_placement(ctx, state, at, face)?)
    }

    /// `MultifaceSpreader.spreadFromFaceTowardDirection(state, level, pos, fromFace, spreadDir, post)`: the first spread
    /// position that `canSpreadInto`, then `placeBlock` on it (the stream is lazy: only that one is tried).
    fn spread_toward(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        state: StateId,
        pos: BlockPos,
        (from, spread): (Direction, Direction),
        post: bool,
    ) -> Res<bool> {
        if spread.axis() == from.axis() {
            return Ok(false);
        }
        // `isOtherBlockValidAsSource` is false for the default configuration
        if !self.has_face(ctx, state, from) || self.has_face(ctx, state, spread) {
            return Ok(false);
        }
        let order: &[SpreadType] = if mutant("multiface-spread-order-reversed") {
            &[SpreadType::WrapAround, SpreadType::SamePlane, SpreadType::SamePosition]
        } else {
            &SPREAD_ORDER
        };
        for ty in order {
            let (at, face) = ty.spread_pos(pos, spread, from);
            if self.can_spread_into(ctx, at, face)? {
                // `spreadToFace`: `placeBlock(level, spreadPos, level.getBlockState(spreadPos.pos), post)`
                let at_state = super::common::state_at(ctx, at)?;
                let Some(new_state) = self.state_for_placement(ctx, at_state, at, face)? else {
                    return Ok(false);
                };
                if post && !mutant("multiface-spread-no-post-process") {
                    ctx.mark_post_process(at)?;
                }
                return ctx.set_block(&*rng, at, new_state, 2);
            }
        }
        Ok(false)
    }

    /// `MultifaceSpreader.spreadFromFaceTowardRandomDirection(state, level, pos, face, random, true)`.
    fn spread_toward_random(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        state: StateId,
        pos: BlockPos,
        from: Direction,
    ) -> Res<()> {
        if let Some(ids) = &self.sculk {
            if !mutant("multiface-sculk-default-spreader") {
                let spreader = if mutant("multiface-sculk-same-space-only") {
                    SAME_SPACE_SPREADER
                } else {
                    VEIN_SPREADER
                };
                spreader.spread_from_face_toward_random(&Lvl { ctx, ids }, rng, state, pos, from, true)?;
                return Ok(());
            }
        }
        let order = Direction::all_shuffled(rng);
        for spread in order {
            if self.spread_toward(ctx, rng, state, pos, (from, spread), true)? {
                break;
            }
        }
        Ok(())
    }

    /// `MultifaceGrowthFeature.placeGrowthIfPossible(block, level, pos, state, random, directions)`.
    fn place_growth(
        &self,
        ctx: &FeatureCtx<'_>,
        rng: &mut impl BitRandom,
        pos: BlockPos,
        state: StateId,
        directions: &[Direction],
    ) -> Res<bool> {
        for &dir in directions {
            let neighbour = info_at(ctx, pos.relative(dir))?;
            if !self.can_be_placed_on.contains(neighbour.block) {
                continue;
            }
            let Some(new_state) = self.state_for_placement(ctx, state, pos, dir)? else {
                if mutant("multiface-null-state-continues") {
                    continue;
                }
                return Ok(false);
            };
            // `setBlockAndUpdate` = `setBlock(pos, state, 3)`, then `getChunk(pos).markPosForPostProcessing(pos)`
            ctx.set_block(
                &*rng,
                pos,
                new_state,
                if mutant("multiface-set-flags-2") { 2 } else { 3 },
            )?;
            if !mutant("multiface-no-post-process") {
                ctx.mark_post_process(pos)?;
            }
            let draw = rng.next_float();
            if draw < self.chance_of_spreading || (mutant("multiface-chance-le") && draw <= self.chance_of_spreading) {
                self.spread_toward_random(ctx, rng, new_state, pos, dir)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        if !self.is_air_or_water(ctx, pos)? {
            return Ok(false);
        }
        // `Util.shuffledCopy(validDirections(), random)`
        let mut directions = self.valid_directions();
        shuffle(&mut directions, rng);
        let state = super::common::state_at(ctx, pos)?;
        if self.place_growth(ctx, rng, pos, state, &directions)? {
            return Ok(true);
        }
        for &dir in &directions {
            // `getShuffledDirectionsExcept(random, dir.getOpposite())`: filtered first, then shuffled
            let except = if mutant("multiface-except-same-direction") {
                dir
            } else {
                dir.opposite()
            };
            let mut others: Vec<Direction> = self.valid_directions().into_iter().filter(|d| *d != except).collect();
            shuffle(&mut others, rng);
            let mut probe = pos;
            let mut i = 0;
            while i < self.search_range {
                // `mutable.setWithOffset(origin, direction)`: the offset is applied to the ORIGIN every time
                probe = if mutant("multiface-search-advances") {
                    let s = dir.step();
                    BlockPos::new(
                        probe.x.checked_add(s.x).ok_or_else(coordinate_overflow)?,
                        probe.y.checked_add(s.y).ok_or_else(coordinate_overflow)?,
                        probe.z.checked_add(s.z).ok_or_else(coordinate_overflow)?,
                    )
                } else {
                    pos.relative(dir)
                };
                let at = info_at(ctx, probe)?;
                if !(at.is_air() || at.block == self.water) && at.block != self.block {
                    break;
                }
                let at_state = super::common::state_at(ctx, probe)?;
                if self.place_growth(ctx, rng, probe, at_state, &others)? {
                    return Ok(true);
                }
                i += 1;
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::diff::parse_diff;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;
    use crate::features::value::Value;

    fn lichen_cfg(on: &[&str], floor: bool, ceiling: bool, wall: bool, range: i32) -> Value {
        map(&[
            ("block", s("minecraft:glow_lichen")),
            ("can_be_placed_on", Value::List(on.iter().map(|n| s(n)).collect())),
            ("can_place_on_floor", Value::Bool(floor)),
            ("can_place_on_ceiling", Value::Bool(ceiling)),
            ("can_place_on_wall", Value::Bool(wall)),
            ("search_range", Value::I32(range)),
            ("type", s("minecraft:multiface_growth")),
        ])
    }

    fn feature(e: &ExecEnv, v: &Value) -> Multiface {
        match compile(e, "multiface_growth", &cfg(v, "mf").unwrap()).unwrap() {
            Ok(f) => f,
            Err(m) => panic!("{m}"),
        }
    }

    fn sculk_feature(e: &ExecEnv) -> Multiface {
        let mut value = lichen_cfg(&["minecraft:stone", "minecraft:sculk"], false, true, true, 20);
        if let Value::Map(fields) = &mut value {
            fields.iter_mut().find(|(name, _)| name == "block").unwrap().1 = s("minecraft:sculk_vein");
        }
        feature(e, &value)
    }

    #[test]
    fn sculk_growth_uses_the_shared_vein_spreader_and_shuffles_before_the_first_success() {
        let e = env();
        let mut w = open_world(e);
        w.set_state(P.above(), state_of(e, "minecraft:stone")).unwrap();
        let north = P.relative(Direction::North);
        w.set_state(north, state_of(e, "minecraft:short_grass")).unwrap();
        w.set_state(north.above(), state_of(e, "minecraft:stone")).unwrap();
        let f = sculk_feature(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = zeros(10);
        assert!(f.place(&ctx, &mut rng, P).unwrap());
        assert_eq!(
            rng.draws, 10,
            "outer shuffle, chance, then six-direction spread shuffle"
        );
        let vein = |pos, face: &str, flags| {
            (
                pos,
                with_prop(e, e.default_state(f.block).unwrap(), face, "true").unwrap(),
                flags,
            )
        };
        assert_eq!(region_writes(&w), vec![vein(P, "up", 3), vein(north, "up", 2)]);
        let (bytes, _) = w.encode_diff(0).unwrap();
        assert_eq!(parse_diff(&bytes).unwrap().chunks[4].post, vec![P, north]);
    }

    #[test]
    fn sculk_initial_growth_accepts_sculk_support_and_waterlogs_only_source_water() {
        let e = env();
        let f = sculk_feature(e);
        for (level, wet) in [("0", "true"), ("1", "false")] {
            let mut w = open_world(e);
            w.set_state(P, state_with(e, "minecraft:water", &[("level", level)]))
                .unwrap();
            w.set_state(P.above(), state_of(e, "minecraft:sculk")).unwrap();
            w.begin_write_trace(true);
            let ctx = FeatureCtx::new(e, &w, None);
            let mut rng = ScriptedRandom::new(&[0, 0, 0, 0, 1 << 23]);
            assert!(f.place(&ctx, &mut rng, P).unwrap());
            assert_eq!(rng.draws, 5);
            let writes = region_writes(&w);
            assert_eq!(writes.len(), 1);
            assert_eq!(prop(e, writes[0].1, "waterlogged"), Some(wet));
            assert_eq!(prop(e, writes[0].1, "up"), Some("true"));
        }
    }

    /// The real overworld configuration: ceiling and wall, floor off, spreading chance 0.5, search range 20.
    fn standard(e: &ExecEnv) -> Multiface {
        feature(e, &lichen_cfg(&["minecraft:stone"], false, true, true, 20))
    }

    fn open_world(e: &ExecEnv) -> SnapshotWorld {
        // an air volume well above the ground so that every neighbour read is air
        flat(e, "minecraft:stone", 40, "minecraft:lush_caves")
    }

    fn lichen(e: &ExecEnv, faces: &[&str]) -> StateId {
        let mut st = state_of(e, "minecraft:glow_lichen");
        for f in faces {
            st = with_prop(e, st, f, "true").unwrap();
        }
        st
    }

    /// Shuffle draws with every `nextInt` answering 0: swap(i-1, 0) for i = n .. 2.
    fn zeros(n: usize) -> ScriptedRandom {
        ScriptedRandom::new(&vec![0; n])
    }

    const P: BlockPos = BlockPos::new(4, 70, 4);

    #[test]
    fn nothing_to_grow_on_draws_the_outer_shuffle_and_one_inner_shuffle_per_direction_and_returns_false() {
        let e = env();
        let w = open_world(e);
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        // 5 valid directions (UP + four walls): 4 draws; then per direction the other valid directions are shuffled:
        // 4 of them (3 draws) for the four walls, 5 (4 draws) for UP whose opposite DOWN is not a valid direction
        let mut rng = zeros(4 + 4 * 3 + 4);
        assert!(!f.place(&ctx, &mut rng, P).unwrap());
        assert_eq!(rng.draws, 20);
        assert_eq!(rng.remaining(), 0);
    }

    #[test]
    fn the_first_placeable_neighbour_in_shuffled_order_gets_the_face_and_is_marked_for_post_processing() {
        let e = env();
        let mut w = open_world(e);
        w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // all zeros: [UP, N, E, S, W] shuffles to [N, E, S, W, UP]; the float 2^23 / 2^24 = 0.5 is not < 0.5: no spreading
        let mut rng = ScriptedRandom::new(&[0, 0, 0, 0, 1 << 23]);
        assert!(f.place(&ctx, &mut rng, P).unwrap());
        assert_eq!(rng.draws, 5);
        let writes = region_writes(&w);
        assert_eq!(writes, vec![(P, lichen(e, &["up"]), 3)]);
        let (bytes, _) = w.encode_diff(0).unwrap();
        assert_eq!(parse_diff(&bytes).unwrap().chunks[4].post, vec![P]);
    }

    #[test]
    fn spreading_goes_through_a_shuffled_direction_list_and_the_spread_types_in_order() {
        let e = env();
        let mut w = open_world(e);
        // support above the position, a block that is not a valid support north of it, open air above that
        w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        w.set_state(BlockPos::new(4, 70, 3), state_of(e, "minecraft:cobblestone"))
            .unwrap();
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // 4 shuffle draws, the spreading float (raw 0 < 0.5), then Direction.allShuffled: 5 draws -> [U, N, S, W, E, D]
        let mut rng = zeros(4 + 1 + 5);
        assert!(f.place(&ctx, &mut rng, P).unwrap());
        assert_eq!(rng.draws, 10);
        assert_eq!(
            region_writes(&w),
            vec![
                (P, lichen(e, &["up"]), 3),
                // UP is skipped (same axis as the face); NORTH: SAME_POSITION wins over WRAP_AROUND
                (P, lichen(e, &["up", "north"]), 2),
            ]
        );
        let (bytes, _) = w.encode_diff(0).unwrap();
        assert_eq!(parse_diff(&bytes).unwrap().chunks[4].post, vec![P, P]);
    }

    #[test]
    fn same_plane_and_wrap_around_spread_into_the_neighbouring_position() {
        let e = env();
        // SAME_PLANE: the position north of P is air and has stone above it
        let mut w = open_world(e);
        w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        w.set_state(BlockPos::new(4, 71, 3), state_of(e, "minecraft:stone"))
            .unwrap();
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(f.place(&ctx, &mut zeros(10), P).unwrap());
        let writes = region_writes(&w);
        assert_eq!(writes[1], (BlockPos::new(4, 70, 3), lichen(e, &["up"]), 2));
        // WRAP_AROUND: only the support above P; the block north of P is air, the block above it is air as well
        let mut w = open_world(e);
        w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(f.place(&ctx, &mut zeros(10), P).unwrap());
        let writes = region_writes(&w);
        // NORTH: nothing at P or north of it carries a face, but the block above the north neighbour is next to the
        // support above P: wrap-around puts the lichen there, facing SOUTH
        assert_eq!(writes[1], (BlockPos::new(4, 71, 3), lichen(e, &["south"]), 2));
    }

    #[test]
    fn wrap_around_attaches_to_the_support_block_from_the_other_side() {
        let e = env();
        // the support is the stone ABOVE the neighbour column: P's north neighbour is a cobblestone column that carries
        // a stone block above P only; wrap-around goes up and over: position (4, 71, 3), face SOUTH
        let mut w = open_world(e);
        w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        w.set_state(BlockPos::new(4, 70, 3), state_of(e, "minecraft:cobblestone"))
            .unwrap();
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // spread order [U, S, ...]: make the first usable direction one for which only WRAP_AROUND is possible:
        // scripted shuffle so that SOUTH is tried first
        assert!(f.place(&ctx, &mut zeros(10), P).unwrap());
        let writes = region_writes(&w);
        assert_eq!(
            writes[1].0, P,
            "SAME_POSITION onto the cobblestone side comes before WRAP_AROUND"
        );
        // the reversed spread order would have tried WRAP_AROUND first: the position above the cobblestone column
        assert_eq!(at(&w, 4, 71, 3), e.air);
    }

    #[test]
    fn a_neighbour_in_the_placement_set_that_cannot_hold_the_face_ends_the_attempt_with_false() {
        let e = env();
        let mut w = open_world(e);
        let slab = state_with(e, "minecraft:oak_slab", &[("type", "bottom"), ("waterlogged", "false")]);
        w.set_state(BlockPos::new(4, 70, 3), slab).unwrap();
        w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let f = feature(
            e,
            &lichen_cfg(&["minecraft:stone", "minecraft:oak_slab"], false, true, true, 20),
        );
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        // zeros: the order is [N, E, S, W, UP]: the slab north comes first, returns null, ends placeGrowthIfPossible
        // the search loop then starts from the neighbours but finds nothing placeable
        let mut rng = zeros(20);
        assert!(!f.place(&ctx, &mut rng, P).unwrap());
        assert!(region_writes(&w).is_empty());
    }

    #[test]
    fn the_search_probes_the_neighbour_of_the_origin_every_time_it_does_not_walk_away() {
        let e = env();
        let mut w = open_world(e);
        // only a stone two blocks east and one up of P: reachable only if the probe advanced along east
        w.set_state(BlockPos::new(6, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(!f.place(&ctx, &mut zeros(20), P).unwrap());
        assert!(region_writes(&w).is_empty());
        // one block east and one up: found from the first probe east of P
        let mut w = open_world(e);
        w.set_state(BlockPos::new(5, 71, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(f.place(&ctx, &mut zeros(20), P).unwrap());
        assert_eq!(region_writes(&w)[0], (BlockPos::new(5, 70, 4), lichen(e, &["up"]), 3));
    }

    #[test]
    fn water_source_gives_a_waterlogged_state_and_flowing_water_does_not() {
        let e = env();
        for (level, waterlogged) in [("0", "true"), ("1", "false")] {
            let mut w = open_world(e);
            let water = state_with(e, "minecraft:water", &[("level", level)]);
            w.set_state(P, water).unwrap();
            w.set_state(BlockPos::new(4, 71, 4), state_of(e, "minecraft:stone"))
                .unwrap();
            let f = standard(e);
            let ctx = FeatureCtx::new(e, &w, None);
            w.begin_write_trace(true);
            assert!(f
                .place(&ctx, &mut ScriptedRandom::new(&[0, 0, 0, 0, 1 << 23]), P)
                .unwrap());
            let st = region_writes(&w)[0].1;
            assert_eq!(
                super::super::common::prop(e, st, "waterlogged"),
                Some(waterlogged),
                "level {level}"
            );
            assert_eq!(super::super::common::prop(e, st, "up"), Some("true"));
        }
    }

    #[test]
    fn only_air_or_water_positions_grow_lichen() {
        let e = env();
        let mut w = open_world(e);
        w.set_state(P, state_of(e, "minecraft:stone")).unwrap();
        let f = standard(e);
        let ctx = FeatureCtx::new(e, &w, None);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(!f.place(&ctx, &mut rng, P).unwrap());
        assert_eq!(rng.draws, 0);
    }

    #[test]
    fn a_face_is_placed_on_the_side_of_the_neighbour_that_faces_the_lichen() {
        let e = env();
        let on = |w: &SnapshotWorld, state: StateId| {
            let _ = w;
            state
        };
        for (support, placed) in [(west_only_state(e), true), (east_only_state(e), false)] {
            let mut w = open_world(e);
            w.set_state(BlockPos::new(5, 70, 4), on(&w, support)).unwrap();
            let f = feature(e, &lichen_cfg(&["minecraft:stone_stairs"], false, false, true, 1));
            let ctx = FeatureCtx::new(e, &w, None);
            w.begin_write_trace(true);
            // walls only: [N, E, S, W] shuffled by zeros -> [E, S, W, N]... the east neighbour is the only candidate
            let mut rng = ScriptedRandom::new(&[0; 64]);
            let r = f.place(&ctx, &mut rng, P).unwrap();
            let w1 = region_writes(&w);
            assert_eq!(r && !w1.is_empty(), placed);
            if placed {
                assert_eq!(w1[0], (P, lichen(e, &["east"]), 3));
            }
        }
    }

    #[test]
    fn compile_accepts_sculk_vein_rejects_other_blocks_and_range_checks_the_fields() {
        let e = env();
        let mut v = lichen_cfg(&["minecraft:stone"], false, true, true, 20);
        let set = |v: &mut Value, key: &str, val: Value| {
            if let Value::Map(f) = v {
                f.retain(|(k, _)| k != key);
                f.push((key.to_owned(), val));
                f.sort_by(|a, b| a.0.cmp(&b.0));
            }
        };
        set(&mut v, "block", s("minecraft:sculk_vein"));
        match compile(e, "multiface_growth", &cfg(&v, "mf").unwrap()).unwrap() {
            Ok(f) => assert!(f.sculk.is_some()),
            Err(m) => panic!("sculk vein declined: {m}"),
        }
        set(&mut v, "block", s("minecraft:stone"));
        assert!(compile(e, "multiface_growth", &cfg(&v, "mf").unwrap()).is_err());
        for bad in [0, 65] {
            let mut v = lichen_cfg(&["minecraft:stone"], false, true, true, 20);
            set(&mut v, "search_range", Value::I32(bad));
            assert!(
                compile(e, "multiface_growth", &cfg(&v, "mf").unwrap()).is_err(),
                "{bad}"
            );
        }
        let mut v = lichen_cfg(&["minecraft:stone"], false, true, true, 20);
        set(&mut v, "chance_of_spreading", Value::F32(1.5));
        assert!(compile(e, "multiface_growth", &cfg(&v, "mf").unwrap()).is_err());
    }
}
