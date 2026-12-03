//! `TreeFeature`: configuration, `place`/`doPlace`, the four position sets and the leaf distance propagation.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.TreeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.TreeFeature$1
// mirror-of: net.minecraft.world.level.levelgen.feature.featuresize.FeatureSize
// mirror-of: net.minecraft.world.level.levelgen.feature.featuresize.TwoLayersFeatureSize
// mirror-of: net.minecraft.world.level.levelgen.feature.featuresize.ThreeLayersFeatureSize
// mirror-of: net.minecraft.world.level.levelgen.structure.BoundingBox
// mirror-of: net.minecraft.world.phys.shapes.BitSetDiscreteVoxelShape

use super::decorator::{Deco, DecoContext, Dp};
use super::foliage::Foliage;
use super::prov::Prov;
use super::root::Root;
use super::shape::{self, Shape};
use super::shared::{self, Lvl, TreeShared};
use super::trunk::Trunk;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::providers::IntProv;
use crate::features::exec::{ExecError, Res};
use crate::features::jdkhash::{union_order, JdkHashSet};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;
use crate::features::value::Value;

/// `LevelWriter.setBlock` flags of every tree write: update neighbours, clients and known shape (`BLOCK_UPDATE_FLAGS`).
pub const BLOCK_UPDATE_FLAGS: i32 = 19;

/// Which of the four `HashSet<BlockPos>` of `TreeFeature.place` a write is recorded in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetKind {
    Roots,
    Trunk,
    Foliage,
    Decoration,
}

/// `FeatureSize`: the width of the free column checked at each height.
#[derive(Clone, Debug)]
pub struct Size {
    pub min_clipped_height: Option<i32>,
    kind: SizeKind,
}

#[derive(Clone, Debug)]
enum SizeKind {
    TwoLayers {
        limit: i32,
        lower: i32,
        upper: i32,
    },
    ThreeLayers {
        limit: i32,
        upper_limit: i32,
        lower: i32,
        middle: i32,
        upper: i32,
    },
}

fn ranged(c: &Cfg<'_>, key: &str, default: i32, lo: i32, hi: i32) -> Res<i32> {
    let v = c.i32_or(key, default)?;
    if v < lo || v > hi {
        return Err(ExecError::Config(format!(
            "{}.{key}: {v} is outside {lo}..={hi}",
            c.what()
        )));
    }
    Ok(v)
}

impl Size {
    pub fn compile(c: &Cfg<'_>) -> Res<Self> {
        let min_clipped_height = match c.get("min_clipped_height") {
            None => None,
            Some(Value::I32(n)) if (0..=80).contains(n) => Some(*n),
            Some(_) => return Err(ExecError::Config("min_clipped_height".into())),
        };
        let kind = match crate::features::exec::cfg::type_name(c)? {
            "two_layers_feature_size" => SizeKind::TwoLayers {
                limit: ranged(c, "limit", 1, 0, 81)?,
                lower: ranged(c, "lower_size", 0, 0, 16)?,
                upper: ranged(c, "upper_size", 1, 0, 16)?,
            },
            "three_layers_feature_size" => SizeKind::ThreeLayers {
                limit: ranged(c, "limit", 1, 0, 80)?,
                upper_limit: ranged(c, "upper_limit", 1, 0, 80)?,
                lower: ranged(c, "lower_size", 0, 0, 16)?,
                middle: ranged(c, "middle_size", 1, 0, 16)?,
                upper: ranged(c, "upper_size", 1, 0, 16)?,
            },
            other => return Err(ExecError::Unsupported(format!("feature size {other}"))),
        };
        Ok(Self {
            min_clipped_height,
            kind,
        })
    }

    /// `FeatureSize.getSizeAtHeight(treeHeight, yo)`.
    pub fn size_at_height(&self, tree_height: i32, y: i32) -> i32 {
        match self.kind {
            SizeKind::TwoLayers { limit, lower, upper } => {
                if y < limit {
                    lower
                } else {
                    upper
                }
            }
            SizeKind::ThreeLayers {
                limit,
                upper_limit,
                lower,
                middle,
                upper,
            } => {
                if y < limit {
                    lower
                } else if y >= tree_height.wrapping_sub(upper_limit) {
                    upper
                } else {
                    middle
                }
            }
        }
    }
}

/// `TreeConfiguration` (the 26.3 record fields of `TreeFeature`), compiled.
#[derive(Clone, Debug)]
pub struct TreeCfg {
    pub trunk_provider: Prov,
    pub trunk: Trunk,
    pub foliage_provider: Prov,
    pub foliage: Foliage,
    pub root: Option<Root>,
    pub size: Size,
    pub decorators: Vec<Deco>,
    pub ignore_vines: bool,
    pub below_trunk: Prov,
    pub sh: TreeShared,
}

impl TreeCfg {
    pub fn compile(env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        use crate::features::exec::cfg::cfg;
        let decorators = match c.req("decorators")? {
            Value::List(items) => items.iter().map(|v| Deco::compile(env, v)).collect::<Res<Vec<_>>>()?,
            _ => return Err(ExecError::Config("decorators must be a list".into())),
        };
        let root = match c.get("root_placer") {
            None => None,
            Some(v) => Some(Root::compile(env, &cfg(v, "root_placer")?)?),
        };
        Ok(Self {
            trunk_provider: Prov::compile(env, c.req("trunk_provider")?)?,
            trunk: Trunk::compile(env, &cfg(c.req("trunk_placer")?, "trunk_placer")?)?,
            foliage_provider: Prov::compile(env, c.req("foliage_provider")?)?,
            foliage: Foliage::compile(env, &cfg(c.req("foliage_placer")?, "foliage_placer")?)?,
            root,
            size: Size::compile(&cfg(c.req("minimum_size")?, "minimum_size")?)?,
            decorators,
            ignore_vines: c.bool_or("ignore_vines", false)?,
            below_trunk: Prov::compile(env, c.req("below_trunk_provider")?)?,
            sh: TreeShared::new(env)?,
        })
    }
}

/// The four sets of `TreeFeature.place`.
#[derive(Default)]
pub struct Sets {
    pub roots: JdkHashSet<BlockPos>,
    pub trunk: JdkHashSet<BlockPos>,
    pub foliage: JdkHashSet<BlockPos>,
    pub decoration: JdkHashSet<BlockPos>,
}

impl Sets {
    fn of(&mut self, k: SetKind) -> &mut JdkHashSet<BlockPos> {
        match k {
            SetKind::Roots => &mut self.roots,
            SetKind::Trunk => &mut self.trunk,
            SetKind::Foliage => &mut self.foliage,
            SetKind::Decoration => &mut self.decoration,
        }
    }

    /// True when a set met two distinct equal-hash positions in one tree bin: vanilla's iteration order is then
    /// decided by identity hashes and cannot be reproduced.
    pub fn tie_break_hit(&self) -> bool {
        self.roots.counters().tie_break_hit
            || self.trunk.counters().tie_break_hit
            || self.foliage.counters().tie_break_hit
            || self.decoration.counters().tie_break_hit
    }
}

/// One tree placement: the level view, the shared random source, the configuration and the four sets.
pub struct P<'a, R: BitRandom> {
    pub lv: Lvl<'a>,
    pub rng: &'a mut R,
    pub cfg: &'a TreeCfg,
    pub sets: Sets,
}

/// The flags of the tree placers' block writes (`setBlock(pos, state, 19)`: update neighbours, clients and known shape;
/// bit 16 keeps the write out of the post-processing marks of mushrooms, soul sand and magma).
pub fn tree_write_flags() -> i32 {
    if mutant("tree-write-flags-3") {
        3
    } else {
        BLOCK_UPDATE_FLAGS
    }
}

/// `StructureTemplate.updateShapeAtEdge` writes with `flags & -2` of 3: neighbour updates off, post-processing marks on.
pub fn shape_edge_flags() -> i32 {
    if mutant("shape-edge-flags") {
        18
    } else {
        3 & -2
    }
}

impl<R: BitRandom> P<'_, R> {
    /// The `BiConsumer`/`FoliageSetter` of the set `kind`: `set.add(pos.immutable()); level.setBlock(pos, state, 19)`.
    pub fn put(&mut self, kind: SetKind, pos: BlockPos, state: StateId) -> Res<()> {
        self.sets.of(kind).insert(pos);
        self.lv.f.set_block(&*self.rng, pos, state, tree_write_flags())?;
        Ok(())
    }

    /// `FoliageSetter.isSet(pos)`.
    pub fn foliage_is_set(&self, pos: BlockPos) -> bool {
        self.sets.foliage.contains(&pos)
    }

    /// `TrunkPlacer.validTreePos`.
    pub fn valid_tree_pos(&self, pos: BlockPos) -> Res<bool> {
        self.cfg.trunk.valid_tree_pos(&self.lv, pos)
    }

    /// `TrunkPlacer.isFree`: a valid tree position or a log.
    pub fn is_free(&self, pos: BlockPos) -> Res<bool> {
        Ok(self.valid_tree_pos(pos)? || self.lv.is_logs(pos)?)
    }

    /// `TrunkPlacer.placeBelowTrunkBlock`: the below-trunk provider's optional state, into the trunk set's setter.
    pub fn place_below_trunk(&mut self, kind: SetKind, pos: BlockPos) -> Res<()> {
        let cfg = self.cfg;
        if let Some(state) = cfg.below_trunk.optional_state(&self.lv, &mut *self.rng, pos)? {
            self.put(kind, pos, state)?;
        }
        Ok(())
    }

    /// `TrunkPlacer.placeLog`.
    pub fn place_log(&mut self, kind: SetKind, pos: BlockPos) -> Res<bool> {
        self.place_log_with(kind, pos, |_, s| Ok(s))
    }

    /// `TrunkPlacer.placeLog(..., Function<BlockState, BlockState>)`.
    pub fn place_log_with(
        &mut self,
        kind: SetKind,
        pos: BlockPos,
        f: impl FnOnce(&Self, StateId) -> Res<StateId>,
    ) -> Res<bool> {
        if !self.valid_tree_pos(pos)? {
            return Ok(false);
        }
        let cfg = self.cfg;
        let state = cfg.trunk_provider.state(&self.lv, &mut *self.rng, pos)?;
        let state = f(self, state)?;
        self.put(kind, pos, state)?;
        Ok(true)
    }

    /// `TrunkPlacer.placeLogIfFree`.
    pub fn place_log_if_free(&mut self, kind: SetKind, pos: BlockPos) -> Res<()> {
        if self.is_free(pos)? {
            self.place_log(kind, pos)?;
        }
        Ok(())
    }

    /// `TreeFeature.getMaxFreeTreeHeight`.
    fn max_free_tree_height(&self, tree_height: i32, origin: BlockPos) -> Res<i32> {
        let mut y = 0i32;
        while i64::from(y) <= i64::from(tree_height) + 1 {
            let r = self.cfg.size.size_at_height(tree_height, y);
            let mut dx = -r;
            while dx <= r {
                let mut dz = -r;
                while dz <= r {
                    let pos = origin.offset(dx, y, dz);
                    let free = self.is_free(pos)?;
                    if !free || (!self.cfg.ignore_vines && self.lv.is_block(pos, self.cfg.sh_vine()?)?) {
                        return Ok(if mutant("tree-free-height-off-by-one") {
                            y - 1
                        } else {
                            y - 2
                        });
                    }
                    dz += 1;
                }
                dx += 1;
            }
            y += 1;
        }
        Ok(tree_height)
    }

    #[cfg(test)]
    pub(crate) fn max_free_tree_height_for_test(&self, tree_height: i32, origin: BlockPos) -> Res<i32> {
        self.max_free_tree_height(tree_height, origin)
    }

    /// `TreeFeature.doPlace`.
    fn do_place(&mut self, origin: BlockPos) -> Res<bool> {
        let cfg = self.cfg;
        let tree_height = cfg.trunk.tree_height(&mut *self.rng)?;
        let foliage_height = cfg.foliage.foliage_height(&mut *self.rng, tree_height)?;
        let trunk_height = tree_height.wrapping_sub(if mutant("tree-trunk-height-minus-foliage") {
            0
        } else {
            foliage_height
        });
        let foliage_radius = cfg.foliage.foliage_radius(&mut *self.rng, trunk_height)?;
        let trunk_origin = match &cfg.root {
            Some(root) => root.trunk_origin(&mut *self.rng, origin)?,
            None => origin,
        };
        let low = origin.y.min(trunk_origin.y);
        let high = origin
            .y
            .max(trunk_origin.y)
            .wrapping_add(tree_height)
            .wrapping_add(if mutant("tree-top-bound-off-by-one") { 0 } else { 1 });
        if low < self.lv.min_y() + 1 || high > self.lv.max_y() + 1 {
            return Ok(false);
        }
        let free_height = self.max_free_tree_height(tree_height, trunk_origin)?;
        if free_height < tree_height {
            match cfg.size.min_clipped_height {
                None => return Ok(false),
                Some(min) if free_height < min && !mutant("tree-min-clipped-ignored") => return Ok(false),
                Some(_) => {}
            }
        }
        if let Some(root) = &cfg.root {
            if !root.place_roots(self, origin, trunk_origin)? {
                return Ok(false);
            }
        }
        let attachments = cfg.trunk.place_trunk(self, free_height, trunk_origin)?;
        for a in &attachments {
            cfg.foliage
                .create_foliage(self, free_height, a, foliage_height, foliage_radius)?;
        }
        Ok(true)
    }

    /// `TreeFeature.place`.
    pub fn place(&mut self, origin: BlockPos) -> Res<bool> {
        let placed = self.do_place(origin)?;
        if self.placement_failed(placed) {
            return Ok(false);
        }
        let cfg = self.cfg;
        if !cfg.decorators.is_empty() {
            let cx = DecoContext::new(&self.sets)?;
            let mut dp = Dp {
                lv: self.lv,
                rng: &mut *self.rng,
                deco: Some(&mut self.sets.decoration),
            };
            for d in &cfg.decorators {
                d.place(&mut dp, &cx)?;
            }
        }
        if self.sets.tie_break_hit() {
            return Err(ExecError::Unsupported(
                "hash set tie break (identity hash order)".into(),
            ));
        }
        // BoundingBox.encapsulatingPositions(concat(roots, trunk, foliage, decoration)), in that iteration order
        let mut bounds: Option<[i32; 6]> = None;
        for p in self
            .sets
            .roots
            .iter()
            .chain(self.sets.trunk.iter())
            .chain(self.sets.foliage.iter())
            .chain(self.sets.decoration.iter())
        {
            match &mut bounds {
                None => bounds = Some([p.x, p.y, p.z, p.x, p.y, p.z]),
                Some(b) => {
                    b[0] = b[0].min(p.x);
                    b[1] = b[1].min(p.y);
                    b[2] = b[2].min(p.z);
                    b[3] = b[3].max(p.x);
                    b[4] = b[4].max(p.y);
                    b[5] = b[5].max(p.z);
                }
            }
        }
        let Some(b) = bounds else {
            return Ok(false);
        };
        let shape = self.update_leaves(&b)?;
        if !mutant("tree-no-shape-edge") {
            shape::update_shape_at_edge(self, &shape)?;
        }
        Ok(true)
    }

    fn placement_failed(&self, placed: bool) -> bool {
        !placed
            || (self.sets.trunk.is_empty() && (self.sets.foliage.is_empty() || mutant("tree-empty-check-trunk-only")))
    }

    #[cfg(test)]
    pub(crate) fn placement_failed_for_test(&self, placed: bool) -> bool {
        self.placement_failed(placed)
    }

    /// `TreeFeature.updateLeaves(level, bounds, trunk, decoration, roots)`.
    fn update_leaves(&mut self, b: &[i32; 6]) -> Res<Shape> {
        let mut shape = Shape::new(b)?;
        let env = self.lv.env();
        let mut layers: Vec<JdkHashSet<BlockPos>> = (0..7).map(|_| JdkHashSet::new()).collect();
        for pos in union_order(&self.sets.decoration, &self.sets.roots) {
            if shape.inside(pos) {
                shape.fill(pos);
            }
        }
        #[cfg(test)]
        setlog::push("B".into());
        #[cfg(test)]
        for p in self.sets.trunk.iter() {
            setlog::push(format!("A 0 {} {} {}", p.x, p.y, p.z));
        }
        layers[0].add_all(self.sets.trunk.iter().cloned());
        let mut i = 0usize;
        loop {
            while i < 7 && layers[i].is_empty() {
                i += 1;
            }
            if i >= 7 {
                break;
            }
            let first = if mutant("tree-layer-last") {
                layers[i].iter().last().cloned()
            } else {
                layers[i].iter().next().cloned()
            };
            let Some(pos) = first else {
                break;
            };
            #[cfg(test)]
            setlog::push(format!("R {i} {} {} {}", pos.x, pos.y, pos.z));
            layers[i].iterator_remove(&pos);
            if !shape.inside(pos) {
                continue;
            }
            if i != 0 {
                let state = self.lv.state_id(pos)?;
                let with = shared::with_prop(env, state, "distance", &i.to_string())?;
                self.lv.f.set_block(&*self.rng, pos, with, BLOCK_UPDATE_FLAGS)?;
            }
            shape.fill(pos);
            for dir in crate::features::dir::Direction::values() {
                let n = pos.relative(*dir);
                if !shape.inside(n) || (shape.is_full(n) && !mutant("tree-full-voxel-revisited")) {
                    continue;
                }
                let state = self.lv.state_id(n)?;
                let Some(od) = self.optional_distance_at(state)? else {
                    continue;
                };
                let nd = if mutant("tree-leaf-distance-no-min") {
                    i as i32 + 1
                } else {
                    od.min(i as i32 + 1)
                };
                if nd < 7 {
                    #[cfg(test)]
                    setlog::push(format!("A {nd} {} {} {}", n.x, n.y, n.z));
                    layers[nd as usize].insert(n);
                    i = i.min(nd as usize);
                }
            }
        }
        let hit = layers.iter().any(|l| l.counters().tie_break_hit);
        if hit {
            return Err(ExecError::Unsupported(
                "hash set tie break (identity hash order)".into(),
            ));
        }
        Ok(shape)
    }

    /// `LeavesBlock.getOptionalDistanceAt`.
    pub fn optional_distance_at(&self, state: StateId) -> Res<Option<i32>> {
        let env = self.lv.env();
        let info = env.state(state)?;
        if self.cfg.sh.prevents_nearby_leaf_decay.contains(info.block) && !mutant("tree-prevents-decay-tag-ignored") {
            return Ok(Some(0));
        }
        Ok(match shared::prop(env, state, "distance") {
            Some(v) => Some(
                v.parse::<i32>()
                    .map_err(|_| ExecError::Registry("distance property value".into()))?,
            ),
            None => None,
        })
    }
}

impl TreeCfg {
    /// Block index of `minecraft:vine` (`TreeFeature.isVine`).
    pub fn sh_vine(&self) -> Res<u32> {
        Ok(self.sh.vine)
    }
}

/// `TreeFeature.place(level, generator, random, pos)`.
pub fn place_tree<R: BitRandom>(cfg: &TreeCfg, ctx: &FeatureCtx<'_>, rng: &mut R, origin: BlockPos) -> Res<bool> {
    let mut p = P {
        lv: Lvl { f: ctx, sh: &cfg.sh },
        rng,
        cfg,
        sets: Sets::default(),
    };
    p.place(origin)
}

#[allow(unused)]
fn _unused(_: IntProv) {}

/// Debug log of the `updateLeaves` set operations (test builds only, enabled by `setlog::enable`).
#[cfg(test)]
pub mod setlog {
    use std::cell::RefCell;
    thread_local! {
        static LOG: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    }
    pub fn enable() {
        LOG.with(|l| *l.borrow_mut() = Some(Vec::new()));
    }
    pub fn push(line: String) {
        LOG.with(|l| {
            if let Some(v) = l.borrow_mut().as_mut() {
                v.push(line);
            }
        });
    }
    pub fn take() -> Vec<String> {
        LOG.with(|l| l.borrow_mut().take().unwrap_or_default())
    }
}
