//! WP6S: the multiface spreading the sculk veins use (`MultifaceSpreader` with the `SculkVeinBlock` configuration) and the
//! `MultifaceBlock` placement helpers that spreading calls. Only the sculk vein is modelled; the generic multiface growth
//! feature (glow lichen and others) belongs to the vegetation package.
//!
// mirror-of: net.minecraft.world.level.block.MultifaceSpreader
// mirror-of: net.minecraft.world.level.block.MultifaceBlock
// mirror-of: net.minecraft.world.level.block.MultifaceSpreadeableBlock
// mirror-of: net.minecraft.world.level.block.SculkVeinBlock
// mirror-of: net.minecraft.world.level.block.MultifaceSpreader$SpreadType
// mirror-of: net.minecraft.world.level.block.MultifaceSpreader$SpreadPos
// mirror-of: net.minecraft.world.level.block.MultifaceSpreader$SpreadConfig
// mirror-of: net.minecraft.world.level.block.MultifaceSpreader$DefaultSpreaderConfig
// mirror-of: net.minecraft.world.level.block.SculkVeinBlock$SculkVeinSpreaderConfig

use super::env::{StateId, StateInfo};
use super::feature::FeatureCtx;
use super::sculk_ids::{full_collision_block, SculkIds, VEIN_WATERLOGGED};
use super::world::WorldView;
use super::Res;
use crate::features::dir::Direction;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

/// `MultifaceSpreader.SpreadType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadType {
    SamePosition,
    SamePlane,
    WrapAround,
}

/// `MultifaceSpreader.DEFAULT_SPREAD_ORDER` and the same-position-only order of `SculkVeinBlock.sameSpaceSpreader`.
pub const DEFAULT_SPREAD_ORDER: &[SpreadType] =
    &[SpreadType::SamePosition, SpreadType::SamePlane, SpreadType::WrapAround];
pub const SAME_SPACE_ORDER: &[SpreadType] = &[SpreadType::SamePosition];

/// `MultifaceSpreader.SpreadPos`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpreadPos {
    pub pos: BlockPos,
    pub face: Direction,
}

impl SpreadType {
    /// `SpreadType.getSpreadPos(pos, spreadDirection, fromFace)`.
    pub fn spread_pos(self, pos: BlockPos, to: Direction, from: Direction) -> SpreadPos {
        match self {
            Self::SamePosition => SpreadPos { pos, face: to },
            Self::SamePlane => SpreadPos {
                pos: pos.relative(to),
                face: from,
            },
            Self::WrapAround => SpreadPos {
                pos: pos.relative(to).relative(from),
                face: to.opposite(),
            },
        }
    }
}

/// The level as the sculk code sees it: world reads and region writes with the draw clock of the trace.
pub struct Lvl<'a, 'b> {
    pub ctx: &'b FeatureCtx<'a>,
    pub ids: &'b SculkIds,
}

impl<'a> Lvl<'a, '_> {
    /// `getBlockState(pos)`: the state id and its per-state data.
    #[inline]
    pub fn state(&self, pos: BlockPos) -> Res<(StateId, &'a StateInfo)> {
        let id = self.ctx.world.state_id(pos)?;
        Ok((id, self.ctx.env.state(id)?))
    }

    #[inline]
    pub fn info(&self, id: StateId) -> Res<&'a StateInfo> {
        self.ctx.env.state(id)
    }

    /// `setBlock(pos, state, flags)` of the world-generation region.
    #[inline]
    pub fn set(&self, rng: &impl BitRandom, pos: BlockPos, state: StateId, flags: i32) -> Res<bool> {
        self.ctx.set_block(rng, pos, state, flags)
    }

    /// `setBlockAndUpdate(pos, state)`: flags 3.
    #[inline]
    pub fn set_and_update(&self, rng: &impl BitRandom, pos: BlockPos, state: StateId) -> Res<bool> {
        self.set(rng, pos, state, 3)
    }

    /// `FluidState.isSourceOfType(Fluids.WATER)` of a state: the still water type.
    #[inline]
    pub fn is_water_source(&self, info: &StateInfo) -> bool {
        self.ids.is_water_type(info)
    }

    /// `MultifaceBlock.canAttachTo(level, dir, pos, state)`: the neighbour's support shape or collision shape has a full
    /// face towards the new face. A collision face is full only where the support face is or the collision shape is a
    /// full cube (leaves, chorus flower): checked against the JVM for every state by `golden/features/wp6s`.
    #[inline]
    pub fn can_attach_to_state(&self, dir: Direction, neighbour: &StateInfo) -> bool {
        neighbour.face_sturdy_full(dir.opposite() as usize)
            || (full_collision_block(neighbour) && !mutant("sculk-attach-ignores-collision"))
    }

    /// `MultifaceBlock.canAttachTo(level, pos, dir)`.
    pub fn can_attach_to(&self, pos: BlockPos, dir: Direction) -> Res<bool> {
        let (_, neighbour) = self.state(pos.relative(dir))?;
        Ok(self.can_attach_to_state(dir, neighbour))
    }
}

/// The vein configuration of `MultifaceSpreader` (`SculkVeinSpreaderConfig`), with its spread types.
#[derive(Clone, Copy, Debug)]
pub struct VeinSpreader {
    pub types: &'static [SpreadType],
}

pub const VEIN_SPREADER: VeinSpreader = VeinSpreader {
    types: DEFAULT_SPREAD_ORDER,
};
pub const SAME_SPACE_SPREADER: VeinSpreader = VeinSpreader {
    types: SAME_SPACE_ORDER,
};

impl VeinSpreader {
    /// `MultifaceSpreader.spreadFromFaceTowardRandomDirection`: shuffle all six directions before trying any, then
    /// stop at the first successful placement. The feature's chance draw precedes this shuffle.
    pub fn spread_from_face_toward_random(
        self,
        lv: &Lvl<'_, '_>,
        rng: &mut impl BitRandom,
        state: StateId,
        pos: BlockPos,
        from: Direction,
        post_process: bool,
    ) -> Res<Option<SpreadPos>> {
        let order = if mutant("sculk-random-spread-unshuffled") {
            Direction::ALL.to_vec()
        } else {
            Direction::all_shuffled(rng)
        };
        let info = lv.info(state)?;
        for to in order {
            let placed = self.spread_from_face_toward_direction(lv, rng, state, info, pos, from, to, post_process)?;
            if placed.is_some() {
                return Ok(placed);
            }
        }
        Ok(None)
    }

    /// `SculkVeinSpreaderConfig.isOtherBlockValidAsSource`: anything but a sculk vein.
    #[inline]
    fn other_valid(lv: &Lvl<'_, '_>, info: &StateInfo) -> bool {
        !lv.ids.is_vein(info) || mutant("sculk-vein-source-all")
    }

    /// `SpreadConfig.canSpreadFrom(state, dir)`.
    #[inline]
    fn can_spread_from(lv: &Lvl<'_, '_>, state: StateId, info: &StateInfo, dir: Direction) -> bool {
        Self::other_valid(lv, info) || lv.ids.has_face(state, dir)
    }

    /// `MultifaceSpreader.spreadAll(state, level, pos, postProcess)`: the number of faces placed.
    pub fn spread_all(
        self,
        lv: &Lvl<'_, '_>,
        rng: &impl BitRandom,
        state: StateId,
        pos: BlockPos,
        post_process: bool,
    ) -> Res<i64> {
        let info = lv.info(state)?;
        let mut total = 0i64;
        for &from in Direction::values() {
            if !Self::can_spread_from(lv, state, info, from) {
                continue;
            }
            total += self.spread_from_face_toward_all(lv, rng, state, info, pos, from, post_process)?;
        }
        Ok(total)
    }

    #[allow(clippy::too_many_arguments)]
    fn spread_from_face_toward_all(
        self,
        lv: &Lvl<'_, '_>,
        rng: &impl BitRandom,
        state: StateId,
        info: &StateInfo,
        pos: BlockPos,
        from: Direction,
        post_process: bool,
    ) -> Res<i64> {
        let mut count = 0i64;
        for &to in Direction::values() {
            if self
                .spread_from_face_toward_direction(lv, rng, state, info, pos, from, to, post_process)?
                .is_some()
            {
                count += 1;
            }
        }
        Ok(count)
    }

    /// `spreadFromFaceTowardDirection`: pick the first spread type that can spread, then place the face.
    #[allow(clippy::too_many_arguments)]
    pub fn spread_from_face_toward_direction(
        self,
        lv: &Lvl<'_, '_>,
        rng: &impl BitRandom,
        state: StateId,
        info: &StateInfo,
        pos: BlockPos,
        from: Direction,
        to: Direction,
        post_process: bool,
    ) -> Res<Option<SpreadPos>> {
        let Some(spread) = self.get_spread_from_face_toward_direction(lv, state, info, pos, from, to)? else {
            return Ok(None);
        };
        // spreadToFace: read the target, ask the config to place the block
        let (target_id, target_info) = lv.state(spread.pos)?;
        if Self::place_block(lv, rng, spread, target_id, target_info, post_process)? {
            Ok(Some(spread))
        } else {
            Ok(None)
        }
    }

    /// `MultifaceSpreader.getSpreadFromFaceTowardDirection(state, level, pos, from, to, canSpreadInto)`.
    fn get_spread_from_face_toward_direction(
        self,
        lv: &Lvl<'_, '_>,
        state: StateId,
        info: &StateInfo,
        pos: BlockPos,
        from: Direction,
        to: Direction,
    ) -> Res<Option<SpreadPos>> {
        if to.axis() == from.axis() {
            return Ok(None);
        }
        if !Self::other_valid(lv, info) && (!lv.ids.has_face(state, from) || lv.ids.has_face(state, to)) {
            return Ok(None);
        }
        let count = self.types.len();
        for k in 0..count {
            let t = if mutant("sculk-spread-order-reversed") {
                self.types[count - 1 - k]
            } else {
                self.types[k]
            };
            let spread = t.spread_pos(pos, to, from);
            if Self::can_spread_into(lv, pos, spread)? {
                return Ok(Some(spread));
            }
        }
        Ok(None)
    }

    /// `SculkVeinSpreaderConfig` / `DefaultSpreaderConfig.canSpreadInto`.
    fn can_spread_into(lv: &Lvl<'_, '_>, pos: BlockPos, spread: SpreadPos) -> Res<bool> {
        let (id, state) = lv.state(spread.pos)?;
        Ok(Self::state_can_be_replaced(lv, pos, spread.pos, spread.face, state)?
            && Self::is_valid_state_for_placement(lv, id, state, spread.pos, spread.face)?)
    }

    /// `SculkVeinSpreaderConfig.stateCanBeReplaced(level, pos, spreadPos, face, state)`.
    fn state_can_be_replaced(
        lv: &Lvl<'_, '_>,
        pos: BlockPos,
        spread_pos: BlockPos,
        face: Direction,
        state: &StateInfo,
    ) -> Res<bool> {
        let ids = lv.ids;
        let (_, beyond) = lv.state(spread_pos.relative(face))?;
        if (beyond.block == ids.sculk || beyond.block == ids.catalyst || beyond.block == ids.moving_piston)
            && !mutant("sculk-vein-replaces-sculk")
        {
            return Ok(false);
        }
        if manhattan(pos, spread_pos) == 2 && !mutant("sculk-vein-skips-wrap-check") {
            let mid = pos.relative(face.opposite());
            let (_, mid_state) = lv.state(mid)?;
            if mid_state.face_sturdy_full(face as usize) {
                return Ok(false);
            }
        }
        if state.fluid != 0 && !ids.is_water_type(state) && !mutant("sculk-vein-fluid-check-dropped") {
            return Ok(false);
        }
        if ids.fire.contains(state.block) && !mutant("sculk-vein-fire-allowed") {
            return Ok(false);
        }
        // state.canBeReplaced() || DefaultSpreaderConfig.stateCanBeReplaced
        Ok(state.replaceable()
            || state.is_air()
            || ids.is_vein(state)
            || (state.block == ids.water && ids.is_water_type(state)))
    }

    /// `MultifaceBlock.isValidStateForPlacement(level, state, pos, face)` of the sculk vein (every face is supported).
    fn is_valid_state_for_placement(
        lv: &Lvl<'_, '_>,
        id: StateId,
        state: &StateInfo,
        pos: BlockPos,
        face: Direction,
    ) -> Res<bool> {
        if lv.ids.is_vein(state) && lv.ids.has_face(id, face) {
            return Ok(false);
        }
        lv.can_attach_to(pos, face)
    }

    /// `MultifaceBlock.getStateForPlacement(state, level, pos, face)` of the sculk vein.
    pub(crate) fn state_for_placement(
        lv: &Lvl<'_, '_>,
        id: StateId,
        state: &StateInfo,
        pos: BlockPos,
        face: Direction,
    ) -> Res<Option<StateId>> {
        if !Self::is_valid_state_for_placement(lv, id, state, pos, face)? {
            return Ok(None);
        }
        let base_code = if lv.ids.is_vein(state) {
            lv.ids.vein_code(id) & 0x7f
        } else if lv.is_water_source(state) {
            VEIN_WATERLOGGED
        } else {
            0
        };
        let code = base_code | (1 << face as u8);
        Ok(Some(lv.ids.vein_by_code[usize::from(code)]))
    }

    /// `SpreadConfig.placeBlock(level, spreadPos, state, postProcess)`.
    fn place_block(
        lv: &Lvl<'_, '_>,
        rng: &impl BitRandom,
        spread: SpreadPos,
        id: StateId,
        state: &StateInfo,
        post_process: bool,
    ) -> Res<bool> {
        let Some(new_state) = Self::state_for_placement(lv, id, state, spread.pos, spread.face)? else {
            return Ok(false);
        };
        if post_process && !mutant("sculk-vein-no-post-process") {
            lv.ctx.mark_post_process(spread.pos)?;
        }
        lv.set(rng, spread.pos, new_state, 2)
    }

    /// `SculkVeinBlock.regrow(level, pos, state, facings)`: veins on every attachable face of `faces` (bit = ordinal).
    pub fn regrow(lv: &Lvl<'_, '_>, rng: &impl BitRandom, pos: BlockPos, state: &StateInfo, faces: u8) -> Res<bool> {
        let mut code = 0u8;
        let mut any = false;
        for &dir in Direction::values() {
            if faces & (1 << dir as u8) != 0 && lv.can_attach_to(pos, dir)? {
                code |= 1 << dir as u8;
                any = true;
            }
        }
        if !any {
            return Ok(false);
        }
        if state.fluid != 0 && !mutant("sculk-regrow-ignores-fluid") {
            code |= VEIN_WATERLOGGED;
        }
        lv.set_and_update(rng, pos, lv.ids.vein_by_code[usize::from(code)])?;
        Ok(true)
    }
}

/// `Vec3i.distManhattan` (a float sum, as vanilla computes it).
#[inline]
pub fn manhattan(a: BlockPos, b: BlockPos) -> i32 {
    let dx = b.x.wrapping_sub(a.x).wrapping_abs() as f32;
    let dy = b.y.wrapping_sub(a.y).wrapping_abs() as f32;
    let dz = b.z.wrapping_sub(a.z).wrapping_abs() as f32;
    (dx + dy + dz) as i32
}

/// `Vec3i.distChessboard`.
#[inline]
pub fn chessboard(a: BlockPos, b: BlockPos) -> i32 {
    let dx = a.x.wrapping_sub(b.x).wrapping_abs();
    let dy = a.y.wrapping_sub(b.y).wrapping_abs();
    let dz = a.z.wrapping_sub(b.z).wrapping_abs();
    dx.max(dy).max(dz)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::sculk_ids::VEIN_FACES;
    use crate::features::exec::testing::{env, flat_world, state_of};
    use crate::features::exec::testing_wp4::{state_with, ScriptedRandom};
    use crate::features::exec::world::{SnapshotWorld, WorldView};

    fn ids() -> SculkIds {
        SculkIds::resolve(env()).unwrap()
    }

    fn code(ids: &SculkIds, faces: &[Direction], wet: bool) -> StateId {
        let mut c: u8 = if wet { 0x40 } else { 0 };
        for d in faces {
            c |= 1 << *d as u8;
        }
        ids.vein_by_code[usize::from(c)]
    }

    /// Deepslate up to y 40, air above: the position (4, 41, 4) is an air block resting on the ground.
    fn world() -> SnapshotWorld {
        flat_world(env(), "minecraft:deepslate", 40)
    }

    const AIR_POS: BlockPos = BlockPos::new(4, 41, 4);

    fn with_lvl<T>(w: &SnapshotWorld, ids: &SculkIds, f: impl FnOnce(&Lvl<'_, '_>) -> T) -> T {
        let ctx = FeatureCtx::new(env(), w, None);
        f(&Lvl { ctx: &ctx, ids })
    }

    #[test]
    fn a_face_attaches_to_a_full_support_face_or_a_full_cube_collision() {
        let e = env();
        let ids = ids();
        let w = world();
        with_lvl(&w, &ids, |lv| {
            let info = |name: &str, props: &[(&str, &str)]| {
                let id = if props.is_empty() {
                    state_of(e, name)
                } else {
                    state_with(e, name, props)
                };
                e.state(id).unwrap()
            };
            let stone = info("minecraft:stone", &[]);
            let air = info("minecraft:air", &[]);
            let leaves = info(
                "minecraft:oak_leaves",
                &[("distance", "1"), ("persistent", "true"), ("waterlogged", "false")],
            );
            let bottom_slab = info("minecraft:stone_slab", &[("type", "bottom"), ("waterlogged", "false")]);
            for d in Direction::ALL {
                assert!(lv.can_attach_to_state(d, stone));
                assert!(!lv.can_attach_to_state(d, air));
                // leaves have no support face but a full cube collision shape
                assert!(lv.can_attach_to_state(d, leaves), "{d:?}");
            }
            // a vein above a bottom slab (face Up) would rest on the slab's down face, which is full; a vein below it
            // (face Down) would rest on the slab's up face, which is not
            assert!(lv.can_attach_to_state(Direction::Up, bottom_slab));
            assert!(!lv.can_attach_to_state(Direction::Down, bottom_slab));
        });
    }

    #[test]
    fn spreading_from_air_puts_a_vein_face_on_every_solid_neighbour_once() {
        let ids = ids();
        let mut w = world();
        let stone = state_of(env(), "minecraft:stone");
        w.set_state(AIR_POS.relative(Direction::North), stone).unwrap();
        let air = env().air;
        let n = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            SAME_SPACE_SPREADER.spread_all(lv, &r, air, AIR_POS, true).unwrap()
        });
        // floor (Down) and north wall (North): two faces, each placed by the first `from` direction that reaches it
        assert_eq!(n, 2);
        let got = w.state_id(AIR_POS).unwrap();
        assert_eq!(got, code(&ids, &[Direction::Down, Direction::North], false));
        // the post-process mark of every placement
        let diff = w.encode_diff(0).unwrap().0;
        let d = crate::features::exec::testing_wp4::parse_diff(&diff);
        assert_eq!(d.chunks[4].post.len(), 2);
    }

    #[test]
    fn a_vein_replaces_still_water_and_keeps_it_waterlogged_but_not_flowing_water() {
        let ids = ids();
        let mut w = world();
        w.set_state(AIR_POS, ids.water_state).unwrap();
        let air = env().air;
        let n = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            SAME_SPACE_SPREADER.spread_all(lv, &r, air, AIR_POS, true).unwrap()
        });
        assert_eq!(n, 1);
        assert_eq!(w.state_id(AIR_POS).unwrap(), code(&ids, &[Direction::Down], true));
        let mut w = world();
        let flowing = state_with(env(), "minecraft:water", &[("level", "2")]);
        w.set_state(AIR_POS, flowing).unwrap();
        let n = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            SAME_SPACE_SPREADER
                .spread_all(lv, &r, env().air, AIR_POS, true)
                .unwrap()
        });
        assert_eq!(n, 0, "flowing water is neither replaceable nor still water");
        // lava is neither
        let mut w = world();
        w.set_state(AIR_POS, state_with(env(), "minecraft:lava", &[("level", "0")]))
            .unwrap();
        let n = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            SAME_SPACE_SPREADER
                .spread_all(lv, &r, env().air, AIR_POS, true)
                .unwrap()
        });
        assert_eq!(n, 0);
    }

    #[test]
    fn a_vein_adds_faces_to_a_vein_and_does_not_repeat_a_face_it_has() {
        let ids = ids();
        let mut w = world();
        let stone = state_of(env(), "minecraft:stone");
        w.set_state(AIR_POS.relative(Direction::East), stone).unwrap();
        let down = code(&ids, &[Direction::Down], false);
        w.set_state(AIR_POS, down).unwrap();
        let n = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            // the vein is not "other valid": it spreads from its own Down face only, toward the two perpendicular faces
            // that can hold a vein, and the east wall is reached by the same-position spread of that face
            VEIN_SPREADER.spread_all(lv, &r, down, AIR_POS, true).unwrap()
        });
        assert!(n >= 1, "{n}");
        let got = ids.vein_code(w.state_id(AIR_POS).unwrap());
        assert!(
            got & VEIN_FACES & (1 << Direction::Down as u8) != 0,
            "the old face stays"
        );
        assert!(
            got & VEIN_FACES & (1 << Direction::East as u8) != 0,
            "the east face is added: {got:#x}"
        );
    }

    #[test]
    fn the_first_spread_type_that_applies_wins_and_a_full_snow_layer_makes_two_apply() {
        // A full snow layer is replaceable and has full faces: from a sculk block at P, from = Up and to = North,
        // SAME_PLANE (a vein on the top face of P+North, attached to the snow above it) and WRAP_AROUND (a vein on the
        // snow itself, attached to the stone above P) both apply; the vanilla order picks SAME_PLANE.
        let ids = ids();
        let mut w = world();
        let p = BlockPos::new(4, 50, 4);
        let snow = state_with(env(), "minecraft:snow", &[("layers", "8")]);
        let stone = state_of(env(), "minecraft:stone");
        let info = env().state(snow).unwrap();
        assert!(info.replaceable() && lv_full(info), "the premise: a full snow layer");
        w.set_state(p, ids.sculk_state).unwrap();
        w.set_state(p.above(), stone).unwrap();
        w.set_state(p.above().relative(Direction::North), snow).unwrap();
        let t1 = p.relative(Direction::North);
        let sculk = ids.sculk_state;
        with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            VEIN_SPREADER.spread_all(lv, &r, sculk, p, true).unwrap();
        });
        let up = ids.vein_code(w.state_id(t1).unwrap());
        assert!(
            up & 0x80 != 0 && up & (1 << Direction::Up as u8) != 0,
            "{up:#x}: the vein on the top face of P+North"
        );
        assert_eq!(
            w.state_id(p.above().relative(Direction::North)).unwrap(),
            snow,
            "the snow itself is not replaced"
        );
    }

    fn lv_full(info: &StateInfo) -> bool {
        full_collision_block(info) || (0..6).all(|f| info.face_sturdy_full(f))
    }

    #[test]
    fn a_vein_replaces_replaceable_plants_but_not_fire() {
        let ids = ids();
        let air = env().air;
        let run = |state: StateId| {
            let mut w = world();
            w.set_state(AIR_POS, state).unwrap();
            let n = with_lvl(&w, &ids, |lv| {
                let r = ScriptedRandom::new(&[]);
                SAME_SPACE_SPREADER.spread_all(lv, &r, air, AIR_POS, true).unwrap()
            });
            (n, w.state_id(AIR_POS).unwrap())
        };
        let grass = state_of(env(), "minecraft:short_grass");
        assert_eq!(
            run(grass),
            (1, code(&ids, &[Direction::Down], false)),
            "short grass is replaceable"
        );
        let fire = state_with(
            env(),
            "minecraft:fire",
            &[
                ("age", "0"),
                ("east", "false"),
                ("north", "false"),
                ("south", "false"),
                ("up", "false"),
                ("west", "false"),
            ],
        );
        assert_eq!(run(fire), (0, fire), "the fire tag is never replaced");
        let soul_fire = state_of(env(), "minecraft:soul_fire");
        assert_eq!(run(soul_fire), (0, soul_fire));
    }

    #[test]
    fn regrow_places_the_attachable_faces_and_waterlogs_for_any_fluid() {
        let ids = ids();
        let mut w = world();
        let stone = state_of(env(), "minecraft:stone");
        w.set_state(AIR_POS.relative(Direction::South), stone).unwrap();
        let faces = (1u8 << Direction::Down as u8) | (1 << Direction::Up as u8) | (1 << Direction::South as u8);
        let air_info = env().state(env().air).unwrap();
        let ok = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            VeinSpreader::regrow(lv, &r, AIR_POS, air_info, faces).unwrap()
        });
        assert!(ok);
        assert_eq!(
            w.state_id(AIR_POS).unwrap(),
            code(&ids, &[Direction::Down, Direction::South], false),
            "up has nothing to attach to"
        );
        // lava counts as a fluid: the new vein is waterlogged although nothing is water
        let mut w = world();
        let lava = state_with(env(), "minecraft:lava", &[("level", "0")]);
        let lava_info = env().state(lava).unwrap();
        w.set_state(AIR_POS, lava).unwrap();
        let ok = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            VeinSpreader::regrow(lv, &r, AIR_POS, lava_info, 1 << Direction::Down as u8).unwrap()
        });
        assert!(ok);
        assert_eq!(w.state_id(AIR_POS).unwrap(), code(&ids, &[Direction::Down], true));
        // no attachable face: nothing is written
        let w = world();
        let ok = with_lvl(&w, &ids, |lv| {
            let r = ScriptedRandom::new(&[]);
            VeinSpreader::regrow(lv, &r, AIR_POS, air_info, 1 << Direction::Up as u8).unwrap()
        });
        assert!(!ok);
        assert_eq!(w.state_id(AIR_POS).unwrap(), env().air);
    }

    #[test]
    fn spread_types_pick_the_vanilla_positions_and_faces() {
        let p = BlockPos::new(10, 20, 30);
        use Direction::{East, North, Up};
        assert_eq!(
            SpreadType::SamePosition.spread_pos(p, East, Up),
            SpreadPos { pos: p, face: East }
        );
        assert_eq!(
            SpreadType::SamePlane.spread_pos(p, East, Up),
            SpreadPos {
                pos: p.relative(East),
                face: Up
            }
        );
        assert_eq!(
            SpreadType::WrapAround.spread_pos(p, East, North),
            SpreadPos {
                pos: p.relative(East).relative(North),
                face: Direction::West
            }
        );
        assert_eq!(
            DEFAULT_SPREAD_ORDER,
            &[SpreadType::SamePosition, SpreadType::SamePlane, SpreadType::WrapAround]
        );
        assert_eq!(manhattan(BlockPos::ZERO, BlockPos::new(1, -2, 3)), 6);
        assert_eq!(chessboard(BlockPos::ZERO, BlockPos::new(1, -2, 3)), 3);
    }
}
