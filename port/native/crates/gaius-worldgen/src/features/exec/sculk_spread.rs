//! WP6S: `SculkSpreader` (the world-generation spreader), its `ChargeCursor` and the `SculkBehaviour` of the blocks a cursor
//! can stand on (sculk, sculk vein, anything else). The exact order of random draws and of block writes follows the 26.3
//! bytecode: the cursor list order, `Util.shuffledCopy` of the neighbour offsets, `Direction.allShuffled`, the draw order of
//! `SculkBlock.attemptUseCharge` and of the vein placement.
//!
//! The level-event call of `updateCursors` (`Math.log1p` of the charge) only feeds a particle event, which the
//! `WorldGenRegion` ignores: no host `Math` call is needed and none is made.
//!
// mirror-of: net.minecraft.world.level.block.SculkSpreader
// mirror-of: net.minecraft.world.level.block.SculkSpreader$ChargeCursor
// mirror-of: net.minecraft.world.level.block.SculkBehaviour
// mirror-of: net.minecraft.world.level.block.SculkBlock
// mirror-of: net.minecraft.world.level.block.SculkVeinBlock
// mirror-of: net.minecraft.world.level.blockscan.BlockMatcher
// mirror-of: net.minecraft.world.level.blockscan.BoxBlockMatcher
// mirror-of: net.minecraft.world.level.blockscan.BlockScanUtils
// mirror-of: net.minecraft.core.Vec3i

use super::env::{StateId, StateInfo};
use super::providers::next_bounded;
use super::sculk_ids::{SculkIds, VEIN_FACES, VEIN_MARK};
use super::sculk_multiface::{chessboard, manhattan, Lvl, VeinSpreader, SAME_SPACE_SPREADER, VEIN_SPREADER};
use super::{ExecError, Res};
use crate::features::dir::Direction;
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};
use crate::features::util::shuffled_copy;

/// `SculkSpreader.MAX_CURSORS`, `MAX_CHARGE`, `MAX_CURSOR_DISTANCE`, `ChargeCursor.MAX_WORLDGEN_SPREAD`.
pub const MAX_CURSORS: usize = 32;
pub const MAX_CHARGE: i32 = 1000;
pub const MAX_CURSOR_DISTANCE: i32 = 1024;
pub const MAX_WORLDGEN_SPREAD: i32 = 12;
/// `SculkSpreader.MAX_GROWTH_RATE_RADIUS`, `SHRIEKER_PLACEMENT_RATE`.
pub const MAX_GROWTH_RATE_RADIUS: i32 = 24;
pub const SHRIEKER_PLACEMENT_RATE: i32 = 11;

/// `SculkSpreader.createWorldGenSpreader()`: world generation, tag `SCULK_REPLACEABLE_WORLD_GEN`, growth cost 50,
/// no-growth radius 1, charge decay rate 5, additional decay rate 10.
pub const GROWTH_SPAWN_COST: i32 = 50;
pub const NO_GROWTH_RADIUS: i32 = 1;
pub const CHARGE_DECAY_RATE: i32 = 5;
pub const ADDITIONAL_DECAY_RATE: i32 = 10;

/// `ChargeCursor.NON_CORNER_NEIGHBOURS`: the 18 offsets of the 3x3x3 cube without the centre and the corners, in
/// `BlockPos.betweenClosedStream` order (x fastest, then y, then z) of the unfiltered cube.
pub const NON_CORNER_NEIGHBOURS: [[i32; 3]; 18] = [
    [0, -1, -1],
    [-1, 0, -1],
    [0, 0, -1],
    [1, 0, -1],
    [0, 1, -1],
    [-1, -1, 0],
    [0, -1, 0],
    [1, -1, 0],
    [-1, 0, 0],
    [1, 0, 0],
    [-1, 1, 0],
    [0, 1, 0],
    [1, 1, 0],
    [0, -1, 1],
    [-1, 0, 1],
    [0, 0, 1],
    [1, 0, 1],
    [0, 1, 1],
];

/// The `SculkBehaviour` a block state selects (`ChargeCursor.getBlockBehaviour`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behaviour {
    /// `SculkBehaviour.DEFAULT`
    Default,
    /// `SculkBlock`
    Sculk,
    /// `SculkVeinBlock`
    Vein,
}

impl Behaviour {
    fn of(ids: &SculkIds, info: &StateInfo) -> Self {
        if info.block == ids.sculk {
            Self::Sculk
        } else if info.block == ids.vein {
            Self::Vein
        } else {
            Self::Default
        }
    }

    /// `SculkBehaviour.canChangeBlockStateOnSpread`: only `SculkBlock` says no.
    fn can_change_block_state_on_spread(self) -> bool {
        self != Self::Sculk
    }

    /// `updateDecayDelay`: the default behaviour decays, the sculk blocks keep the delay at 1.
    fn update_decay_delay(self, delay: i32) -> i32 {
        if self == Self::Default && !mutant("sculk-decay-delay-stuck") {
            delay.wrapping_sub(1).max(0)
        } else {
            1
        }
    }
}

/// One charge cursor: `ChargeCursor` with the facings as a bit set over `Direction.ordinal()` (`None` = vanilla `null`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargeCursor {
    pub pos: BlockPos,
    pub charge: i32,
    pub update_delay: i32,
    pub decay_delay: i32,
    pub facings: Option<u8>,
}

impl ChargeCursor {
    /// `new ChargeCursor(pos, charge)`: decay delay 1, update delay 0, no facings.
    pub fn new(pos: BlockPos, charge: i32) -> Self {
        Self {
            pos,
            charge,
            update_delay: 0,
            decay_delay: 1,
            facings: None,
        }
    }
}

/// The world-generation `SculkSpreader`.
pub struct SculkSpreader<'a, 'b, 'c> {
    lv: &'c Lvl<'a, 'b>,
    pub cursors: Vec<ChargeCursor>,
}

impl<'a, 'b, 'c> SculkSpreader<'a, 'b, 'c> {
    pub fn new(lv: &'c Lvl<'a, 'b>) -> Self {
        Self {
            lv,
            cursors: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cursors.clear();
    }

    /// `addCursors(pos, charge)`: cursors of at most `MAX_CHARGE` each, silently capped at `MAX_CURSORS` in total.
    pub fn add_cursors(&mut self, pos: BlockPos, mut charge: i32) {
        while charge > 0 {
            let c = charge.min(MAX_CHARGE);
            if self.cursors.len() < MAX_CURSORS || mutant("sculk-cursor-cap-ignored") {
                self.cursors.push(ChargeCursor::new(pos, c));
            }
            charge -= c;
        }
    }

    /// `updateCursors(level, pos, random, spreadVeins)` of a world-generation spreader: every cursor updates in list order;
    /// those that keep charge stay. (Merging of cursors on the same position only exists outside world generation.)
    pub fn update_cursors<R: BitRandom>(&mut self, rng: &mut R, origin: BlockPos, spread_veins: bool) -> Res<()> {
        if self.cursors.is_empty() {
            return Ok(());
        }
        let cursors = std::mem::take(&mut self.cursors);
        let mut next = Vec::with_capacity(cursors.len());
        for mut cursor in cursors {
            if chessboard(cursor.pos, origin) > MAX_CURSOR_DISTANCE && !mutant("sculk-unreasonable-kept") {
                continue;
            }
            self.update_cursor(&mut cursor, rng, origin, spread_veins)?;
            if cursor.charge <= 0 {
                continue;
            }
            next.push(cursor);
        }
        self.cursors = next;
        Ok(())
    }

    /// `ChargeCursor.update(level, origin, random, spreader, spreadVeins)`.
    fn update_cursor<R: BitRandom>(
        &self,
        c: &mut ChargeCursor,
        rng: &mut R,
        origin: BlockPos,
        spread_veins: bool,
    ) -> Res<()> {
        let lv = self.lv;
        // shouldUpdate: a cursor without charge never updates; world generation always updates
        if c.charge <= 0 {
            return Ok(());
        }
        if c.update_delay > 0 && !mutant("sculk-update-delay-ignored") {
            c.update_delay -= 1;
            return Ok(());
        }
        let (mut sid, mut info) = lv.state(c.pos)?;
        let mut behaviour = Behaviour::of(lv.ids, info);
        if spread_veins
            && self.attempt_spread_vein(behaviour, rng, c.pos, sid, info, c.facings)?
            && behaviour.can_change_block_state_on_spread()
        {
            (sid, info) = lv.state(c.pos)?;
            behaviour = Behaviour::of(lv.ids, info);
        }
        c.charge = self.attempt_use_charge(behaviour, c, rng, origin, spread_veins)?;
        if c.charge <= 0 {
            self.on_discharged(behaviour, rng, sid, info, c.pos)?;
            return Ok(());
        }
        match self.valid_movement_pos(rng, c.pos, origin)? {
            Some(new_pos) => {
                self.on_discharged(behaviour, rng, sid, info, c.pos)?;
                c.pos = new_pos;
                (sid, info) = lv.state(new_pos)?;
            }
            None => {
                // world generation: the cursor ends here
                self.on_discharged(behaviour, rng, sid, info, c.pos)?;
                c.charge = 0;
                return Ok(());
            }
        }
        if info.block == lv.ids.sculk || info.block == lv.ids.vein {
            // MultifaceBlock.availableFaces: the faces of a vein, none for sculk
            let code = lv.ids.vein_code(sid);
            if !mutant("sculk-facings-never-updated") {
                c.facings = Some(if code & VEIN_MARK != 0 { code & VEIN_FACES } else { 0 });
            }
        }
        c.decay_delay = behaviour.update_decay_delay(c.decay_delay);
        c.update_delay = 1;
        Ok(())
    }

    /// `SculkBehaviour.attemptSpreadVein(level, pos, state, facings, worldGeneration)`.
    fn attempt_spread_vein(
        &self,
        behaviour: Behaviour,
        rng: &impl BitRandom,
        pos: BlockPos,
        sid: StateId,
        info: &StateInfo,
        facings: Option<u8>,
    ) -> Res<bool> {
        let lv = self.lv;
        match behaviour {
            Behaviour::Sculk | Behaviour::Vein => Ok(VEIN_SPREADER.spread_all(lv, rng, sid, pos, true)? > 0),
            Behaviour::Default => match facings {
                None => {
                    // SCULK_VEIN.getSameSpaceSpreader().spreadAll(level.getBlockState(pos), ...)
                    let (id, _) = lv.state(pos)?;
                    let spreader = if mutant("sculk-same-space-full-order") {
                        VEIN_SPREADER
                    } else {
                        SAME_SPACE_SPREADER
                    };
                    Ok(spreader.spread_all(lv, rng, id, pos, true)? > 0)
                }
                Some(faces) if faces != 0 => {
                    if info.is_air() || (lv.ids.is_water_type(info) && !mutant("sculk-regrow-air-only")) {
                        VeinSpreader::regrow(lv, rng, pos, info, faces)
                    } else {
                        Ok(false)
                    }
                }
                Some(_) => Ok(VEIN_SPREADER.spread_all(lv, rng, sid, pos, true)? > 0),
            },
        }
    }

    /// `SculkBehaviour.attemptUseCharge(cursor, level, origin, random, spreader, spreadVeins)`.
    fn attempt_use_charge(
        &self,
        behaviour: Behaviour,
        c: &ChargeCursor,
        rng: &mut impl BitRandom,
        origin: BlockPos,
        spread_veins: bool,
    ) -> Res<i32> {
        match behaviour {
            Behaviour::Default => Ok(if c.decay_delay > 0 { c.charge } else { 0 }),
            Behaviour::Vein => {
                if spread_veins && self.attempt_place_sculk(rng, c.pos)? {
                    return Ok(c.charge.wrapping_sub(1));
                }
                Ok(if next_bounded(rng, CHARGE_DECAY_RATE)? == 0 {
                    // Mth.floor(charge * 0.5F)
                    if mutant("sculk-vein-charge-not-halved") {
                        c.charge - 1
                    } else {
                        ((c.charge as f32) * 0.5f32).floor() as i32
                    }
                } else {
                    c.charge
                })
            }
            Behaviour::Sculk => self.sculk_block_use_charge(c, rng, origin),
        }
    }

    /// `SculkBlock.attemptUseCharge`.
    fn sculk_block_use_charge(&self, c: &ChargeCursor, rng: &mut impl BitRandom, origin: BlockPos) -> Res<i32> {
        let lv = self.lv;
        let charge = c.charge;
        if charge == 0 || next_bounded(rng, CHARGE_DECAY_RATE)? != 0 {
            return Ok(charge);
        }
        let pos = c.pos;
        // BlockPos.closerThan(origin, noGrowthRadius): distSqr < radius^2
        let radius_sq = f64::from(NO_GROWTH_RADIUS) * f64::from(NO_GROWTH_RADIUS);
        let closer = if mutant("sculk-closer-inclusive") {
            pos.dist_sqr(origin) <= radius_sq
        } else {
            pos.dist_sqr(origin) < radius_sq
        };
        if closer || !self.can_place_growth(pos)? {
            if next_bounded(rng, ADDITIONAL_DECAY_RATE)? != 0 {
                return Ok(charge);
            }
            let penalty = if closer { 1 } else { decay_penalty(pos, origin, charge) };
            return Ok(charge.wrapping_sub(penalty));
        }
        if next_bounded(rng, GROWTH_SPAWN_COST)? < charge {
            let above = if mutant("sculk-growth-at-pos") {
                pos
            } else {
                pos.above()
            };
            let state = self.random_growth_state(rng, above)?;
            lv.set_and_update(rng, above, state)?;
        }
        Ok(0.max(charge.wrapping_sub(GROWTH_SPAWN_COST)))
    }

    /// `SculkBlock.getRandomGrowthState(level, pos, random, isWorldGeneration)`.
    fn random_growth_state(&self, rng: &mut impl BitRandom, pos: BlockPos) -> Res<StateId> {
        let ids = self.lv.ids;
        let rate = if mutant("sculk-shrieker-rate") {
            SHRIEKER_PLACEMENT_RATE - 1
        } else {
            SHRIEKER_PLACEMENT_RATE
        };
        let shrieker = next_bounded(rng, rate)? == 0;
        let (_, here) = self.lv.state(pos)?;
        // the fluid state of the position makes the new block waterlogged (every state of both blocks has the property)
        let wet = here.fluid != 0 && !mutant("sculk-growth-never-wet");
        Ok(match (shrieker, wet) {
            (true, false) => ids.shrieker_dry,
            (true, true) => ids.shrieker_wet,
            (false, false) => ids.sensor_dry,
            (false, true) => ids.sensor_wet,
        })
    }

    /// `SculkBlock.canPlaceGrowth(level, pos)`: air or still water above, and at most two growth inhibitors within
    /// `pos + (-4, 0, -4) .. pos + (4, 2, 4)`.
    fn can_place_growth(&self, pos: BlockPos) -> Res<bool> {
        let lv = self.lv;
        let (_, above) = lv.state(pos.above())?;
        if !above.is_air()
            && (mutant("sculk-growth-air-only") || !(above.block == lv.ids.water && lv.ids.is_water_type(above)))
        {
            return Ok(false);
        }
        let mut matched = 0;
        let (lo, hi) = (pos.offset(-4, 0, -4), pos.offset(4, 2, 4));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let (_, s) = lv.state(BlockPos::new(x, y, z))?;
                    if lv.ids.growth_inhibitors.contains(s.block) {
                        matched += 1;
                        // atMostMatched(2) is false as soon as a third inhibitor is seen
                        if matched > 2 && !mutant("sculk-inhibitor-limit") {
                            return Ok(false);
                        }
                    }
                }
            }
        }
        Ok(true)
    }

    /// `SculkVeinBlock.attemptPlaceSculk(spreader, level, pos, random)`.
    fn attempt_place_sculk(&self, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        let lv = self.lv;
        let (state_id, _) = lv.state(pos)?;
        let order = if mutant("sculk-place-sculk-unshuffled") {
            Direction::ALL.to_vec()
        } else {
            Direction::all_shuffled(rng)
        };
        for dir in order {
            if !lv.ids.has_face(state_id, dir) {
                continue;
            }
            let target = pos.relative(dir);
            let (_, target_info) = lv.state(target)?;
            if !(if mutant("sculk-replaceable-tag-swap") {
                lv.ids.replaceable.contains(target_info.block)
            } else {
                lv.ids.replaceable_world_gen.contains(target_info.block)
            }) {
                continue;
            }
            let sculk = lv.ids.sculk_state;
            lv.set_and_update(rng, target, sculk)?;
            // Block.pushEntitiesUp: the region has no entities
            VEIN_SPREADER.spread_all(lv, rng, sculk, target, true)?;
            let opposite = dir.opposite();
            for &d in Direction::values() {
                if d == opposite {
                    continue;
                }
                let neighbour = target.relative(d);
                let (nid, ninfo) = lv.state(neighbour)?;
                if lv.ids.is_vein(ninfo) {
                    self.vein_on_discharged(rng, nid, neighbour)?;
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// `SculkBehaviour.onDischarged(level, state, pos, random)`.
    fn on_discharged(
        &self,
        behaviour: Behaviour,
        rng: &impl BitRandom,
        sid: StateId,
        info: &StateInfo,
        pos: BlockPos,
    ) -> Res<()> {
        if behaviour == Behaviour::Vein && self.lv.ids.is_vein(info) {
            self.vein_on_discharged(rng, sid, pos)?;
        }
        Ok(())
    }

    /// `SculkVeinBlock.onDischarged`: faces that touch sculk are removed; a vein without a face becomes air or water.
    fn vein_on_discharged(&self, rng: &impl BitRandom, state: StateId, pos: BlockPos) -> Res<()> {
        let lv = self.lv;
        let ids = lv.ids;
        let mut code = ids.vein_code(state);
        if code & VEIN_MARK == 0 {
            // `state.is(this)` was checked by the caller; a state that is no vein cannot be here
            return Err(ExecError::Config(
                "sculk vein discharge on a state that is no vein".into(),
            ));
        }
        for &dir in Direction::values() {
            if code & (1 << dir as u8) != 0 {
                let (_, side) = lv.state(pos.relative(dir))?;
                if side.block == ids.sculk && !mutant("sculk-discharge-keeps-faces") {
                    code &= !(1 << dir as u8);
                }
            }
        }
        let new_state = if code & VEIN_FACES == 0 {
            let (_, here) = lv.state(pos)?;
            if here.fluid == 0 || mutant("sculk-discharge-always-air") {
                ids.air_state
            } else {
                ids.water_state
            }
        } else {
            ids.vein_by_code[usize::from(code & 0x7f)]
        };
        lv.set_and_update(rng, pos, new_state)?;
        Ok(())
    }

    /// `ChargeCursor.getValidMovementPos(level, pos, random, origin, spreader)`.
    fn valid_movement_pos(&self, rng: &mut impl BitRandom, pos: BlockPos, origin: BlockPos) -> Res<Option<BlockPos>> {
        let lv = self.lv;
        let mut result = pos;
        let offsets = if mutant("sculk-neighbours-unshuffled") {
            NON_CORNER_NEIGHBOURS.to_vec()
        } else {
            shuffled_copy(&NON_CORNER_NEIGHBOURS, rng)
        };
        for offset in offsets {
            let candidate = pos.offset(offset[0], offset[1], offset[2]);
            if !can_move_to_pos(origin, candidate) {
                continue;
            }
            let (id, info) = lv.state(candidate)?;
            if (info.block == lv.ids.sculk || info.block == lv.ids.vein)
                && self.is_movement_unobstructed(pos, candidate)?
            {
                result = candidate;
                if self.has_substrate_access(id, info, candidate)? && !mutant("sculk-movement-ignores-substrate") {
                    break;
                }
            }
        }
        Ok(if result == pos { None } else { Some(result) })
    }

    /// `SculkVeinBlock.hasSubstrateAccess(level, state, pos)`: a vein with a face towards a `SCULK_REPLACEABLE` block.
    fn has_substrate_access(&self, id: StateId, info: &StateInfo, pos: BlockPos) -> Res<bool> {
        let lv = self.lv;
        if !lv.ids.is_vein(info) {
            return Ok(false);
        }
        for &dir in Direction::values() {
            if lv.ids.has_face(id, dir) {
                let (_, side) = lv.state(pos.relative(dir))?;
                if lv.ids.replaceable.contains(side.block) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// `ChargeCursor.isMovementUnobstructed(level, from, to)`.
    fn is_movement_unobstructed(&self, from: BlockPos, to: BlockPos) -> Res<bool> {
        if manhattan(from, to) == 1 {
            return Ok(true);
        }
        let (dx, dy, dz) = (
            to.x.wrapping_sub(from.x),
            to.y.wrapping_sub(from.y),
            to.z.wrapping_sub(from.z),
        );
        let dir_x = if dx < 0 { Direction::West } else { Direction::East };
        let dir_y = if dy < 0 { Direction::Down } else { Direction::Up };
        let dir_z = if dz < 0 { Direction::North } else { Direction::South };
        let both = mutant("sculk-unobstructed-and");
        let either = |a: Direction, b: Direction| -> Res<bool> {
            let first = self.is_unobstructed(from, a)?;
            if both {
                Ok(first && self.is_unobstructed(from, b)?)
            } else {
                Ok(first || self.is_unobstructed(from, b)?)
            }
        };
        if dx == 0 {
            either(dir_y, dir_z)
        } else if dy == 0 {
            either(dir_x, dir_z)
        } else {
            either(dir_x, dir_y)
        }
    }

    /// `ChargeCursor.isUnobstructed(level, pos, dir)`: the neighbour has no sturdy face towards `pos`.
    fn is_unobstructed(&self, pos: BlockPos, dir: Direction) -> Res<bool> {
        let (_, info) = self.lv.state(pos.relative(dir))?;
        Ok(!info.face_sturdy_full(dir.opposite() as usize))
    }
}

/// `ChargeCursor.canMoveToPos` of a world-generation spreader: within 12 blocks of the origin horizontally.
#[inline]
fn can_move_to_pos(origin: BlockPos, new_pos: BlockPos) -> bool {
    let dx = i64::from(origin.x) - i64::from(new_pos.x);
    let dz = i64::from(origin.z) - i64::from(new_pos.z);
    let radius = if mutant("sculk-move-radius-13") {
        MAX_WORLDGEN_SPREAD + 1
    } else {
        MAX_WORLDGEN_SPREAD
    };
    dx * dx + dz * dz <= i64::from(radius * radius)
}

/// `SculkBlock.getDecayPenalty(spreader, cursorPos, origin, charge)`: float arithmetic as vanilla.
fn decay_penalty(pos: BlockPos, origin: BlockPos, charge: i32) -> i32 {
    let radius = NO_GROWTH_RADIUS;
    let d = (pos.dist_sqr(origin).sqrt() as f32) - radius as f32;
    let f = d * d;
    let span = MAX_GROWTH_RATE_RADIUS - radius;
    let f1 = (span.wrapping_mul(span)) as f32;
    let f2 = 1.0f32.min(f / f1);
    let floor = if mutant("sculk-penalty-no-floor") { 0 } else { 1 };
    floor.max(((charge as f32) * f2 * 0.5f32) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::feature::FeatureCtx;
    use crate::features::exec::testing::{env, flat_world, state_of};
    use crate::features::exec::testing_wp4::{state_with, ScriptedRandom};
    use crate::features::exec::world::SnapshotWorld;

    struct Setup {
        ids: SculkIds,
        world: SnapshotWorld,
    }

    fn setup() -> Setup {
        let e = env();
        Setup {
            ids: SculkIds::resolve(e).unwrap(),
            world: flat_world(e, "minecraft:deepslate", 40),
        }
    }

    macro_rules! with_spreader {
        ($setup:ident, $sp:ident, $body:block) => {{
            let ctx = FeatureCtx::new(env(), &$setup.world, None);
            let lv = Lvl {
                ctx: &ctx,
                ids: &$setup.ids,
            };
            #[allow(unused_mut)]
            let mut $sp = SculkSpreader::new(&lv);
            $body
        }};
    }

    const ORIGIN: BlockPos = BlockPos::new(4, 40, 10);
    const POS: BlockPos = BlockPos::new(4, 40, 4);
    const AIR_POS: BlockPos = BlockPos::new(4, 41, 4);

    fn put_sculk(s: &mut Setup, pos: BlockPos) {
        let id = s.ids.sculk_state;
        s.world.set_state(pos, id).unwrap();
    }

    #[test]
    fn the_decay_penalty_is_float_arithmetic_with_a_floor_of_one() {
        // values recomputed with float32 arithmetic (Python numpy) from the bytecode of SculkBlock.getDecayPenalty
        let at = |d2: i32, charge: i32| {
            // a position with the wanted squared horizontal distance from the origin
            let (dx, dz) = match d2 {
                144 => (12, 0),
                9 => (3, 0),
                25 => (5, 0),
                100 => (10, 0),
                441 => (21, 0),
                2 => (1, 1),
                4 => (2, 0),
                _ => unreachable!(),
            };
            decay_penalty(BlockPos::new(dx, 0, dz), BlockPos::ZERO, charge)
        };
        assert_eq!(at(144, 1000), 114);
        assert_eq!(at(9, 1000), 3);
        assert_eq!(at(25, 100), 1);
        assert_eq!(at(100, 500), 38);
        assert_eq!(at(441, 1000), 378);
        assert_eq!(at(2, 1000), 1);
        assert_eq!(at(4, 40), 1);
    }

    #[test]
    fn sculk_use_charge_rolls_decay_first_then_the_extra_decay_at_the_origin() {
        let mut s = setup();
        put_sculk(&mut s, POS);
        with_spreader!(s, sp, {
            let c = ChargeCursor::new(POS, 100);
            // no decay roll: the charge stays and only one draw was made
            let mut r = ScriptedRandom::new(&[1]);
            assert_eq!(sp.sculk_block_use_charge(&c, &mut r, POS).unwrap(), 100);
            assert_eq!(r.draws, 1);
            // at the origin the cursor is "closer": the extra roll decides, then the charge falls by exactly one
            let mut r = ScriptedRandom::new(&[0, 0]);
            assert_eq!(sp.sculk_block_use_charge(&c, &mut r, POS).unwrap(), 99);
            assert_eq!(r.draws, 2);
            let mut r = ScriptedRandom::new(&[0, 3]);
            assert_eq!(sp.sculk_block_use_charge(&c, &mut r, POS).unwrap(), 100);
            // one block away from the origin is not closer than a radius of one
            let mut r = ScriptedRandom::new(&[0, 50 * 4 + 7, 5]);
            let far = ChargeCursor::new(POS, 100);
            let _ = sp.sculk_block_use_charge(&far, &mut r, POS.offset(1, 0, 0)).unwrap();
            assert_eq!(
                r.draws, 3,
                "decay roll, growth roll, growth state roll of a block that can grow"
            );
        });
    }

    #[test]
    fn sculk_growth_places_a_sensor_or_a_shrieker_above_and_costs_fifty() {
        let mut s = setup();
        put_sculk(&mut s, POS);
        let above = POS.above();
        // [decay roll, growth roll (< charge), shrieker roll]
        for (roll, want) in [(5, s.ids.sensor_dry), (0, s.ids.shrieker_dry)] {
            with_spreader!(s, sp, {
                let c = ChargeCursor::new(POS, 100);
                let mut r = ScriptedRandom::new(&[0, 3, roll]);
                assert_eq!(sp.sculk_block_use_charge(&c, &mut r, ORIGIN).unwrap(), 50);
                assert_eq!(r.draws, 3);
                assert_eq!(sp.lv.state(above).unwrap().0, want);
            });
            s.world.set_state(above, s.ids.air_state).unwrap();
        }
        // a growth roll at or above the charge places nothing and still costs the spawn cost (never below zero)
        with_spreader!(s, sp, {
            let c = ChargeCursor::new(POS, 30);
            let mut r = ScriptedRandom::new(&[0, 40]);
            assert_eq!(sp.sculk_block_use_charge(&c, &mut r, ORIGIN).unwrap(), 0);
            assert_eq!(sp.lv.state(above).unwrap().0, s.ids.air_state);
            let c = ChargeCursor::new(POS, 30);
            let mut r = ScriptedRandom::new(&[0, 29, 5]);
            assert_eq!(sp.sculk_block_use_charge(&c, &mut r, ORIGIN).unwrap(), 0);
            assert_eq!(sp.lv.state(above).unwrap().0, s.ids.sensor_dry, "29 < 30 places");
        });
        // still water above makes the growth waterlogged; flowing water above blocks growth
        s.world.set_state(above, s.ids.water_state).unwrap();
        with_spreader!(s, sp, {
            let c = ChargeCursor::new(POS, 100);
            let mut r = ScriptedRandom::new(&[0, 3, 0]);
            assert_eq!(sp.sculk_block_use_charge(&c, &mut r, ORIGIN).unwrap(), 50);
            assert_eq!(sp.lv.state(above).unwrap().0, s.ids.shrieker_wet);
        });
        let flowing = state_with(env(), "minecraft:water", &[("level", "1")]);
        s.world.set_state(above, flowing).unwrap();
        with_spreader!(s, sp, {
            let c = ChargeCursor::new(POS, 100);
            // not a growth spot: the extra decay roll follows the first roll, and the penalty applies on a zero roll
            let mut r = ScriptedRandom::new(&[0, 0]);
            let left = sp.sculk_block_use_charge(&c, &mut r, ORIGIN).unwrap();
            assert_eq!(r.draws, 2);
            assert_eq!(left, 100 - decay_penalty(POS, ORIGIN, 100));
        });
    }

    #[test]
    fn growth_inhibitors_within_the_box_stop_growth_from_the_third_one() {
        let mut s = setup();
        put_sculk(&mut s, POS);
        let sensor = s.ids.sensor_dry;
        // the box is x-4..x+4, y..y+2, z-4..z+4 around the cursor
        let inside = [
            BlockPos::new(0, 40, 0),
            BlockPos::new(8, 42, 8),
            BlockPos::new(0, 42, 8),
            BlockPos::new(8, 41, 0),
        ];
        let outside = [
            BlockPos::new(-1, 40, 4),
            BlockPos::new(9, 40, 4),
            BlockPos::new(4, 39, 4),
            BlockPos::new(4, 43, 4),
        ];
        for p in outside {
            s.world.set_state(p, sensor).unwrap();
        }
        with_spreader!(s, sp, {
            assert!(
                sp.can_place_growth(POS).unwrap(),
                "inhibitors outside the box do not count"
            );
        });
        s.world.set_state(inside[0], sensor).unwrap();
        s.world.set_state(inside[1], s.ids.shrieker_dry).unwrap();
        with_spreader!(s, sp, {
            assert!(sp.can_place_growth(POS).unwrap(), "two inhibitors are still fine");
        });
        for p in &inside[2..] {
            s.world.set_state(*p, sensor).unwrap();
            let blocked = with_spreader!(s, sp, { !sp.can_place_growth(POS).unwrap() });
            assert!(blocked, "three or more inhibitors block growth ({p:?})");
        }
        // a stone block above blocks growth whatever the inhibitors
        let mut t = setup();
        let stone = super::super::testing::state_of(env(), "minecraft:stone");
        t.world.set_state(POS.above(), stone).unwrap();
        with_spreader!(t, sp, {
            assert!(!sp.can_place_growth(POS).unwrap());
        });
    }

    #[test]
    fn a_vein_discharge_drops_the_faces_that_touch_sculk_and_becomes_air_or_water_without_faces() {
        let mut s = setup();
        let table = s.ids.vein_by_code;
        let code = move |faces: &[Direction], wet: bool| {
            let mut c: u8 = if wet { 0x40 } else { 0 };
            for d in faces {
                c |= 1 << *d as u8;
            }
            table[usize::from(c)]
        };
        let vein = code(&[Direction::Down, Direction::North], false);
        s.world.set_state(POS, vein).unwrap();
        put_sculk(&mut s, POS.relative(Direction::North));
        let only_north = code(&[Direction::North], false);
        with_spreader!(s, sp, {
            let r = ScriptedRandom::new(&[]);
            sp.vein_on_discharged(&r, vein, POS).unwrap();
            assert_eq!(sp.lv.state(POS).unwrap().0, code(&[Direction::Down], false));
            // the last face against sculk: the vein turns into air (dry) ...
            sp.lv.set_and_update(&r, POS, only_north).unwrap();
            sp.vein_on_discharged(&r, only_north, POS).unwrap();
            assert_eq!(sp.lv.state(POS).unwrap().0, s.ids.air_state);
        });
        // ... or into still water when the position holds a fluid
        let wet_north = code(&[Direction::North], true);
        s.world.set_state(POS, wet_north).unwrap();
        with_spreader!(s, sp, {
            let r = ScriptedRandom::new(&[]);
            sp.vein_on_discharged(&r, wet_north, POS).unwrap();
            assert_eq!(sp.lv.state(POS).unwrap().0, s.ids.water_state);
        });
        // a face without sculk behind it stays
        let mut t = setup();
        let v = t.ids.vein_by_code[usize::from(1u8 << Direction::North as u8)];
        t.world.set_state(POS, v).unwrap();
        with_spreader!(t, sp, {
            let r = ScriptedRandom::new(&[]);
            sp.vein_on_discharged(&r, v, POS).unwrap();
            assert_eq!(sp.lv.state(POS).unwrap().0, v);
        });
    }

    #[test]
    fn cursors_are_split_at_1000_capped_at_32_and_dropped_beyond_1024_blocks() {
        let s = setup();
        with_spreader!(s, sp, {
            sp.add_cursors(POS, 2500);
            assert_eq!(
                sp.cursors.iter().map(|c| c.charge).collect::<Vec<_>>(),
                vec![1000, 1000, 500]
            );
            sp.add_cursors(POS, 0);
            sp.add_cursors(POS, -5);
            assert_eq!(sp.cursors.len(), 3);
            for _ in 0..40 {
                sp.add_cursors(POS, 7);
            }
            assert_eq!(sp.cursors.len(), MAX_CURSORS, "the 33rd cursor is silently dropped");
            sp.clear();
            assert!(sp.cursors.is_empty());
        });
        // a cursor more than 1024 blocks (chessboard) from the origin is dropped without updating; one at exactly 1024 stays
        let mut s = setup();
        put_sculk(&mut s, POS);
        with_spreader!(s, sp, {
            let mut far = ChargeCursor::new(BlockPos::new(POS.x + MAX_CURSOR_DISTANCE + 1, 0, 0), 5);
            far.update_delay = 3;
            let mut edge = ChargeCursor::new(BlockPos::new(POS.x + MAX_CURSOR_DISTANCE, 0, 0), 5);
            edge.update_delay = 3;
            sp.cursors = vec![far, edge];
            let mut r = ScriptedRandom::new(&[]);
            sp.update_cursors(&mut r, POS, true).unwrap();
            assert_eq!(sp.cursors.len(), 1);
            assert_eq!(sp.cursors[0].pos.x, POS.x + MAX_CURSOR_DISTANCE);
            assert_eq!(sp.cursors[0].update_delay, 2, "a waiting cursor counts its delay down");
        });
    }

    #[test]
    fn the_default_behaviour_keeps_the_charge_only_while_the_decay_delay_lasts() {
        let s = setup();
        with_spreader!(s, sp, {
            let mut r = ScriptedRandom::new(&[]);
            let mut c = ChargeCursor::new(POS, 40);
            assert_eq!(
                sp.attempt_use_charge(Behaviour::Default, &c, &mut r, ORIGIN, true)
                    .unwrap(),
                40
            );
            c.decay_delay = 0;
            assert_eq!(
                sp.attempt_use_charge(Behaviour::Default, &c, &mut r, ORIGIN, true)
                    .unwrap(),
                0
            );
            assert_eq!(Behaviour::Default.update_decay_delay(1), 0);
            assert_eq!(Behaviour::Default.update_decay_delay(0), 0);
            assert_eq!(Behaviour::Sculk.update_decay_delay(0), 1);
            assert_eq!(Behaviour::Vein.update_decay_delay(5), 1);
            assert!(!Behaviour::Sculk.can_change_block_state_on_spread());
            assert!(Behaviour::Vein.can_change_block_state_on_spread());
            assert!(Behaviour::Default.can_change_block_state_on_spread());
            assert_eq!(r.draws, 0);
        });
    }

    #[test]
    fn the_default_behaviour_regrows_veins_in_air_and_still_water_only() {
        let s = setup();
        let down = 1u8 << Direction::Down as u8;
        let r = ScriptedRandom::new(&[]);
        // air: regrow writes a vein on the attachable face
        with_spreader!(s, sp, {
            let (id, info) = sp.lv.state(AIR_POS).unwrap();
            assert!(sp
                .attempt_spread_vein(Behaviour::Default, &r, AIR_POS, id, info, Some(down))
                .unwrap());
            assert_eq!(
                sp.lv.state(AIR_POS).unwrap().0,
                sp.lv.ids.vein_by_code[usize::from(down)]
            );
        });
        // still water: the vein is waterlogged
        let mut s2 = setup();
        s2.world.set_state(AIR_POS, s2.ids.water_state).unwrap();
        with_spreader!(s2, sp, {
            let (id, info) = sp.lv.state(AIR_POS).unwrap();
            assert!(sp
                .attempt_spread_vein(Behaviour::Default, &r, AIR_POS, id, info, Some(down))
                .unwrap());
            assert_eq!(
                sp.lv.state(AIR_POS).unwrap().0,
                sp.lv.ids.vein_by_code[usize::from(down) | 0x40]
            );
        });
        // flowing water and solid blocks: no regrow
        let mut s3 = setup();
        let flowing = state_with(env(), "minecraft:water", &[("level", "1")]);
        s3.world.set_state(AIR_POS, flowing).unwrap();
        with_spreader!(s3, sp, {
            let (id, info) = sp.lv.state(AIR_POS).unwrap();
            assert!(!sp
                .attempt_spread_vein(Behaviour::Default, &r, AIR_POS, id, info, Some(down))
                .unwrap());
            let (id, info) = sp.lv.state(POS).unwrap();
            assert!(!sp
                .attempt_spread_vein(Behaviour::Default, &r, POS, id, info, Some(down))
                .unwrap());
        });
    }

    #[test]
    fn worldgen_sculk_growth_uses_the_worldgen_replaceable_tag_for_deepslate_variants() {
        let e = env();
        let ids = SculkIds::resolve(e).unwrap();
        let target = POS.relative(Direction::Down);
        let setup_world = |name: &str| {
            let mut s = setup();
            let all_faces = ids.vein_by_code[usize::from(VEIN_FACES)];
            s.world.set_state(POS, all_faces).unwrap();
            let obsidian = state_of(e, "minecraft:obsidian");
            for dir in Direction::ALL {
                if dir != Direction::Down {
                    s.world.set_state(POS.relative(dir), obsidian).unwrap();
                }
            }
            s.world.set_state(target, state_of(e, name)).unwrap();
            s
        };
        for name in ["minecraft:polished_deepslate", "minecraft:deepslate_bricks"] {
            let s = setup_world(name);
            with_spreader!(s, sp, {
                let mut r = ScriptedRandom::new(&[0; 32]);
                assert!(sp.attempt_place_sculk(&mut r, POS).unwrap(), "{name}");
                assert_eq!(sp.lv.state(target).unwrap().0, ids.sculk_state, "{name}");
            });
        }
        let s = setup_world("minecraft:obsidian");
        with_spreader!(s, sp, {
            let mut r = ScriptedRandom::new(&[0; 32]);
            assert!(!sp.attempt_place_sculk(&mut r, POS).unwrap());
            assert_eq!(sp.lv.state(target).unwrap().0, state_of(e, "minecraft:obsidian"));
        });
    }

    #[test]
    fn world_generation_cursors_stay_within_twelve_blocks_of_the_origin() {
        assert!(can_move_to_pos(BlockPos::ZERO, BlockPos::new(12, 0, 0)));
        assert!(!can_move_to_pos(BlockPos::ZERO, BlockPos::new(13, 0, 0)));
        assert!(
            can_move_to_pos(BlockPos::ZERO, BlockPos::new(8, 99, 8)),
            "8*8 + 8*8 = 128 <= 144, any y"
        );
        assert!(!can_move_to_pos(BlockPos::ZERO, BlockPos::new(9, 0, 9)), "162 > 144");
        assert!(can_move_to_pos(BlockPos::ZERO, BlockPos::new(0, 0, -12)));
        let _ = ADDITIONAL_DECAY_RATE;
    }

    #[test]
    fn a_cursor_next_to_a_sturdy_face_is_obstructed_for_diagonal_moves() {
        let mut s = setup();
        // flat world: ground up to y 40; cursor at (4, 41, 4) moves to the diagonal (5, 42, 4)
        let from = BlockPos::new(4, 41, 4);
        let to = BlockPos::new(5, 42, 4);
        with_spreader!(s, sp, {
            // manhattan distance 2: dy != 0 and dx != 0, z equal: dz == 0 is not special, so x and y are tried
            assert!(
                sp.is_movement_unobstructed(from, to).unwrap(),
                "air east and above: unobstructed"
            );
            assert!(
                sp.is_movement_unobstructed(from, from.relative(Direction::East))
                    .unwrap(),
                "adjacent always"
            );
        });
        let stone = super::super::testing::state_of(env(), "minecraft:stone");
        s.world.set_state(from.relative(Direction::East), stone).unwrap();
        with_spreader!(s, sp, {
            assert!(
                sp.is_movement_unobstructed(from, to).unwrap(),
                "one of the two sides is open"
            );
        });
        s.world.set_state(from.relative(Direction::Up), stone).unwrap();
        with_spreader!(s, sp, {
            assert!(!sp.is_movement_unobstructed(from, to).unwrap(), "both sides sturdy");
        });
    }
}
