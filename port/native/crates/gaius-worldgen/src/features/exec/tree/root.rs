//! Root placers (the mangrove root placer).
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.rootplacers.RootPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.rootplacers.MangroveRootPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.rootplacers.MangroveRootPlacement
// mirror-of: net.minecraft.world.level.levelgen.feature.rootplacers.AboveRootPlacement

use super::place::{SetKind, P};
use super::prov::Prov;
use super::shared::{self, PosExt};
use crate::features::dir::{Direction, Plane};
use crate::features::exec::cfg::{cfg, type_name, Cfg};
use crate::features::exec::env::{BlockSet, ExecEnv, FluidSet, StateId};
use crate::features::exec::providers::IntProv;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;

#[derive(Clone, Debug)]
pub struct Above {
    provider: Prov,
    chance: f32,
}

#[derive(Clone, Debug)]
pub struct Root {
    trunk_offset_y: IntProv,
    root_provider: Prov,
    above: Option<Above>,
    can_grow_through: BlockSet,
    muddy_roots_in: BlockSet,
    muddy_provider: Prov,
    max_root_width: i32,
    max_root_length: i32,
    random_skew_chance: f32,
    water: FluidSet,
}

fn unit_float(c: &Cfg<'_>, key: &str) -> Res<f32> {
    let v = c.f32(key)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key}: {v} is outside 0..=1", c.what())));
    }
    Ok(v)
}

fn ranged(c: &Cfg<'_>, key: &str, lo: i32, hi: i32) -> Res<i32> {
    let v = c.i32(key)?;
    if v < lo || v > hi {
        return Err(ExecError::Config(format!(
            "{}.{key}: {v} is outside {lo}..={hi}",
            c.what()
        )));
    }
    Ok(v)
}

impl Root {
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        if type_name(c)? != "mangrove_root_placer" {
            return Err(ExecError::Unsupported(format!("root placer {}", type_name(c)?)));
        }
        let above = match c.get("above_root_placement") {
            None => None,
            Some(v) => {
                let a = cfg(v, "above_root_placement")?;
                Some(Above {
                    provider: Prov::compile(env, a.req("above_root_provider")?)?,
                    chance: unit_float(&a, "above_root_placement_chance")?,
                })
            }
        };
        let m = cfg(c.req("mangrove_root_placement")?, "mangrove_root_placement")?;
        Ok(Self {
            trunk_offset_y: IntProv::compile_in_range(c.req("trunk_offset_y")?, 0, 16)?,
            root_provider: Prov::compile(env, c.req("root_provider")?)?,
            above,
            can_grow_through: env.block_set(m.req("can_grow_through")?)?,
            muddy_roots_in: env.block_set(m.req("muddy_roots_in")?)?,
            muddy_provider: Prov::compile(env, m.req("muddy_roots_provider")?)?,
            max_root_width: ranged(&m, "max_root_width", 1, 12)?,
            max_root_length: ranged(&m, "max_root_length", 1, 64)?,
            random_skew_chance: unit_float(&m, "random_skew_chance")?,
            water: env.fluid_tag("minecraft:water")?,
        })
    }

    /// `RootPlacer.getTrunkOrigin`.
    pub fn trunk_origin<R: BitRandom>(&self, rng: &mut R, origin: BlockPos) -> Res<BlockPos> {
        Ok(origin.up(self.trunk_offset_y.sample(rng)?))
    }

    /// `MangroveRootPlacer.canPlaceRoot`.
    fn can_place_root<R: BitRandom>(&self, p: &P<'_, R>, pos: BlockPos) -> Res<bool> {
        Ok(p.lv.valid_tree_pos(pos)? || self.can_grow_through.contains(p.lv.info(pos)?.block))
    }

    /// `RootPlacer.getPotentiallyWaterloggedState`.
    fn waterlogged<R: BitRandom>(&self, p: &P<'_, R>, pos: BlockPos, state: StateId) -> Res<StateId> {
        let env = p.lv.env();
        if shared::has_prop(env, state, "waterlogged") {
            let wet = self.water.contains(p.lv.info(pos)?.fluid) && !mutant("root-waterlogged-ignored");
            return shared::with_prop(env, state, "waterlogged", if wet { "true" } else { "false" });
        }
        Ok(state)
    }

    /// `MangroveRootPlacer.placeRoots`.
    pub fn place_roots<R: BitRandom>(&self, p: &mut P<'_, R>, origin: BlockPos, trunk_origin: BlockPos) -> Res<bool> {
        let mut list: Vec<BlockPos> = Vec::new();
        let mut cursor = origin;
        while cursor.y < trunk_origin.y {
            if !self.can_place_root(p, cursor)? {
                return Ok(false);
            }
            cursor = cursor.above();
        }
        list.push(trunk_origin.below());
        for dir in Plane::Horizontal.directions() {
            let pos = trunk_origin.relative(*dir);
            let mut roots: Vec<BlockPos> = Vec::new();
            if !self.simulate_roots(p, pos, *dir, trunk_origin, &mut roots, 0)? {
                return Ok(false);
            }
            list.extend(roots);
            list.push(trunk_origin.relative(*dir));
        }
        for pos in list {
            self.place_root(p, pos)?;
        }
        Ok(true)
    }

    fn simulate_roots<R: BitRandom>(
        &self,
        p: &mut P<'_, R>,
        pos: BlockPos,
        dir: Direction,
        trunk_origin: BlockPos,
        list: &mut Vec<BlockPos>,
        depth: i32,
    ) -> Res<bool> {
        let max = self.max_root_length;
        if depth == max || list.len() as i32 > max + i32::from(mutant("root-simulate-limit")) {
            return Ok(false);
        }
        for q in self.potential_root_positions(p, pos, dir, trunk_origin)? {
            if self.can_place_root(p, q)? {
                list.push(q);
                if !self.simulate_roots(p, q, dir, trunk_origin, list, depth + 1)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn potential_root_positions<R: BitRandom>(
        &self,
        p: &mut P<'_, R>,
        pos: BlockPos,
        dir: Direction,
        origin: BlockPos,
    ) -> Res<Vec<BlockPos>> {
        let below = pos.below();
        let front = pos.relative(dir);
        let dist = pos.x.wrapping_sub(origin.x).wrapping_abs()
            + pos.y.wrapping_sub(origin.y).wrapping_abs()
            + pos.z.wrapping_sub(origin.z).wrapping_abs();
        let width = self.max_root_width;
        let skew = self.random_skew_chance;
        if dist > width - if mutant("root-width-band") { 2 } else { 3 } && dist <= width {
            return Ok(if p.rng.next_float() < skew {
                vec![below, front.below()]
            } else {
                vec![below]
            });
        }
        if dist > width {
            return Ok(vec![below]);
        }
        if p.rng.next_float() < skew {
            return Ok(vec![below]);
        }
        Ok(if p.rng.next_boolean() == !mutant("root-front-or-below") {
            vec![front]
        } else {
            vec![below]
        })
    }

    /// `MangroveRootPlacer.placeRoot`.
    fn place_root<R: BitRandom>(&self, p: &mut P<'_, R>, pos: BlockPos) -> Res<()> {
        if self.muddy_roots_in.contains(p.lv.info(pos)?.block) {
            let s = self.muddy_provider.state(&p.lv, &mut *p.rng, pos)?;
            let s = self.waterlogged(p, pos, s)?;
            return p.put(SetKind::Roots, pos, s);
        }
        // RootPlacer.placeRoot
        if !self.can_place_root(p, pos)? {
            return Ok(());
        }
        let s = self.root_provider.state(&p.lv, &mut *p.rng, pos)?;
        let s = self.waterlogged(p, pos, s)?;
        p.put(SetKind::Roots, pos, s)?;
        if let Some(above) = &self.above {
            let up = pos.above();
            if p.rng.next_float() < above.chance && (p.lv.is_air(up)? || mutant("root-above-air-check")) {
                let s = above.provider.state(&p.lv, &mut *p.rng, up)?;
                let s = self.waterlogged(p, up, s)?;
                p.put(SetKind::Roots, up, s)?;
            }
        }
        Ok(())
    }
}
