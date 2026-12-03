//! `HugeRedMushroomFeature` and `HugeBrownMushroomFeature` (`AbstractHugeMushroomFeature`).
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.AbstractHugeMushroomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeRedMushroomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeBrownMushroomFeature

use super::prov::Prov;
use super::shared::{self, Lvl, PosExt, TreeShared};
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::predicate::Pred;
use crate::features::exec::providers::next_bounded;
use crate::features::exec::Res;
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MushroomKind {
    Red,
    Brown,
}

#[derive(Clone, Debug)]
pub struct MushroomCfg {
    kind: MushroomKind,
    cap: Prov,
    stem: Prov,
    foliage_radius: i32,
    can_place_on: Pred,
    replaceable_by_mushrooms: BlockSet,
    sh: TreeShared,
}

impl MushroomCfg {
    pub fn compile(env: &ExecEnv, kind: MushroomKind, c: &Cfg<'_>) -> Res<Self> {
        Ok(Self {
            kind,
            cap: Prov::compile(env, c.req("cap_provider")?)?,
            stem: Prov::compile(env, c.req("stem_provider")?)?,
            foliage_radius: c.i32_or("foliage_radius", 2)?,
            can_place_on: Pred::compile(env, c.req("can_place_on")?)?,
            replaceable_by_mushrooms: env.tag("minecraft:replaceable_by_mushrooms")?.clone(),
            sh: TreeShared::new(env)?,
        })
    }

    /// `getTreeRadiusForHeight(unused, treeHeight, foliageRadius, y)`.
    fn radius_for_height(&self, tree_height: i32, y: i32) -> i32 {
        match self.kind {
            MushroomKind::Red => {
                if y < tree_height && y >= tree_height.wrapping_sub(3) || y == tree_height {
                    self.foliage_radius
                } else {
                    0
                }
            }
            MushroomKind::Brown => {
                if y <= 3 {
                    0
                } else {
                    self.foliage_radius
                }
            }
        }
    }
}

/// `AbstractHugeMushroomFeature.placeMushroomBlock`: only into air or `#replaceable_by_mushrooms`; `setBlockAndUpdate`.
fn place_block<R: BitRandom>(cfg: &MushroomCfg, lv: &Lvl<'_>, rng: &R, pos: BlockPos, state: StateId) -> Res<()> {
    let s = lv.info(pos)?;
    if s.is_air() || (cfg.replaceable_by_mushrooms.contains(s.block) && !mutant("mushroom-replaceable-tag")) {
        lv.f.set_block(rng, pos, state, 3)?;
    }
    Ok(())
}

fn has_four_sides(env: &ExecEnv, s: StateId) -> bool {
    ["west", "east", "north", "south"]
        .iter()
        .all(|p| shared::has_prop(env, s, p))
}

fn set_bool(env: &ExecEnv, s: StateId, name: &str, v: bool) -> Res<StateId> {
    shared::with_prop(env, s, name, if v { "true" } else { "false" })
}

/// `AbstractHugeMushroomFeature.place`.
pub fn place_mushroom<R: BitRandom>(cfg: &MushroomCfg, f: &FeatureCtx<'_>, rng: &mut R, origin: BlockPos) -> Res<bool> {
    let lv = Lvl { f, sh: &cfg.sh };
    let env = lv.env();
    // getTreeHeight
    let mut height = next_bounded(rng, 3)?.wrapping_add(4);
    if next_bounded(rng, 12)? == 0 {
        height = height.wrapping_mul(2);
    }
    // isValidPosition
    if origin.y < lv.min_y() + 1 || origin.y.wrapping_add(height).wrapping_add(1) > lv.max_y() {
        return Ok(false);
    }
    if !cfg.can_place_on.test(&f.pctx, origin.below())? {
        return Ok(false);
    }
    for y in 0..=height {
        let r = cfg.radius_for_height(-1, y) + i32::from(mutant("mushroom-clearance-radius"));
        for dx in -r..=r {
            for dz in -r..=r {
                let s = lv.info(origin.offset(dx, y, dz))?;
                if !s.is_air() && !cfg.sh.leaves.contains(s.block) {
                    return Ok(false);
                }
            }
        }
    }
    // makeCap
    let radius = cfg.foliage_radius;
    match cfg.kind {
        MushroomKind::Red => {
            let mut y = height.wrapping_sub(3);
            while y <= height {
                let r = if y < height || mutant("mushroom-red-cap-top-radius") {
                    radius
                } else {
                    radius.wrapping_sub(1)
                };
                let inner = radius.wrapping_sub(2);
                for dx in -r..=r {
                    for dz in -r..=r {
                        let x_edge = dx == -r || dx == r;
                        let z_edge = dz == -r || dz == r;
                        if y < height && x_edge == z_edge {
                            continue;
                        }
                        let pos = origin.offset(dx, y, dz);
                        let mut state = cfg.cap.state(&lv, rng, origin)?;
                        if has_four_sides(env, state) && shared::has_prop(env, state, "up") {
                            state = set_bool(
                                env,
                                state,
                                "up",
                                y >= height.wrapping_sub(if mutant("mushroom-red-up-face") { 2 } else { 1 }),
                            )?;
                            state = set_bool(env, state, "west", dx < -inner)?;
                            state = set_bool(env, state, "east", dx > inner)?;
                            state = set_bool(env, state, "north", dz < -inner)?;
                            state = set_bool(env, state, "south", dz > inner)?;
                        }
                        place_block(cfg, &lv, &*rng, pos, state)?;
                    }
                }
                y = y.wrapping_add(1);
            }
        }
        MushroomKind::Brown => {
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let (xlow, xhigh) = (dx == -radius, dx == radius);
                    let (zlow, zhigh) = (dz == -radius, dz == radius);
                    let x_edge = xlow || xhigh;
                    let z_edge = zlow || zhigh;
                    if x_edge && z_edge {
                        continue;
                    }
                    let pos = origin.offset(dx, height, dz);
                    let west =
                        xlow || (z_edge && dx == 1i32.wrapping_sub(radius) && !mutant("mushroom-brown-west-inner"));
                    let east = xhigh || (z_edge && dx == radius.wrapping_sub(1));
                    let north = zlow || (x_edge && dz == 1i32.wrapping_sub(radius));
                    let south = zhigh || (x_edge && dz == radius.wrapping_sub(1));
                    let mut state = cfg.cap.state(&lv, rng, origin)?;
                    if has_four_sides(env, state) {
                        state = set_bool(env, state, "west", west)?;
                        state = set_bool(env, state, "east", east)?;
                        state = set_bool(env, state, "north", north)?;
                        state = set_bool(env, state, "south", south)?;
                    }
                    place_block(cfg, &lv, &*rng, pos, state)?;
                }
            }
        }
    }
    // placeTrunk
    for i in 0..height - i32::from(mutant("mushroom-stem-height")) {
        let pos = origin.up(i);
        let state = cfg.stem.state(&lv, rng, origin)?;
        place_block(cfg, &lv, &*rng, pos, state)?;
    }
    Ok(true)
}
