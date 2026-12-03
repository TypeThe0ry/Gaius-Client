//! Foliage placers.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.FoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.FoliagePlacer$FoliageAttachment
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.FoliagePlacer$FoliageSetter
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.BlobFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.BushFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.AcaciaFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.FancyFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.CherryFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.DarkOakFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.MegaJungleFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.MegaPineFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.PineFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.SpruceFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.PoplarFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.RandomSpreadFoliagePlacer

use super::place::{SetKind, P};
use super::shared::{self, PosExt};
use crate::features::dir::{Direction, Plane};
use crate::features::exec::cfg::{type_name, Cfg};
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::providers::{next_bounded, IntProv};
use crate::features::exec::{ExecError, Res};
use crate::features::mth;
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;

/// `FoliagePlacer.FoliageAttachment`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attach {
    pub pos: BlockPos,
    pub radius_offset_xz: i32,
    pub foliage_height_offset: i32,
    pub size_x: i32,
    pub size_z: i32,
}

impl Attach {
    /// `FoliageAttachment(pos, radiusOffset, doubleTrunk)`.
    pub fn new(pos: BlockPos, radius_offset_xz: i32, double_trunk: bool) -> Self {
        let size = if double_trunk { 2 } else { 1 };
        Self {
            pos,
            radius_offset_xz,
            foliage_height_offset: 0,
            size_x: size,
            size_z: size,
        }
    }

    pub fn double_trunk(&self) -> bool {
        self.size_x == 2 && self.size_z == 2
    }
}

/// `FoliagePlacer.foliagePlacerParts`: `radius` and `offset` int providers in 0..=16.
#[derive(Clone, Debug)]
pub struct FoliageBase {
    pub radius: IntProv,
    pub offset: IntProv,
}

impl FoliageBase {
    fn compile(c: &Cfg<'_>) -> Res<Self> {
        Ok(Self {
            radius: IntProv::compile_in_range(c.req("radius")?, 0, 16)?,
            offset: IntProv::compile_in_range(c.req("offset")?, 0, 16)?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum BlobKind {
    Blob,
    Bush,
    Fancy,
}

#[derive(Clone, Debug)]
pub enum Foliage {
    /// Blob, bush and fancy: `height` 0..=16 (the three share `BlobFoliagePlacer.blobParts`).
    Blob {
        kind: BlobKind,
        base: FoliageBase,
        height: i32,
    },
    Acacia(FoliageBase),
    DarkOak(FoliageBase),
    Cherry {
        base: FoliageBase,
        height: IntProv,
        wide_bottom_layer_hole_chance: f32,
        corner_hole_chance: f32,
        hanging_leaves_chance: f32,
        hanging_leaves_extension_chance: f32,
    },
    /// `jungle_foliage_placer` (`MegaJungleFoliagePlacer`).
    MegaJungle {
        base: FoliageBase,
        height: i32,
    },
    MegaPine {
        base: FoliageBase,
        crown_height: IntProv,
    },
    Pine {
        base: FoliageBase,
        height: IntProv,
    },
    Spruce {
        base: FoliageBase,
        trunk_height: IntProv,
    },
    Poplar {
        base: FoliageBase,
        height: IntProv,
        side_hole_chance: f32,
    },
    RandomSpread {
        base: FoliageBase,
        foliage_height: IntProv,
        attempts: i32,
    },
}

fn chance(c: &Cfg<'_>, key: &str) -> Res<f32> {
    let v = c.f32(key)?;
    if !(0.0..=1.0).contains(&v) {
        return Err(ExecError::Config(format!("{}.{key}: {v} is outside 0..=1", c.what())));
    }
    Ok(v)
}

fn height16(c: &Cfg<'_>) -> Res<i32> {
    let height = c.i32("height")?;
    if !(0..=16).contains(&height) {
        return Err(ExecError::Config("foliage height".into()));
    }
    Ok(height)
}

impl Foliage {
    pub fn compile(_env: &ExecEnv, c: &Cfg<'_>) -> Res<Self> {
        let base = || FoliageBase::compile(c);
        Ok(match type_name(c)? {
            "blob_foliage_placer" => Self::Blob {
                kind: BlobKind::Blob,
                base: base()?,
                height: height16(c)?,
            },
            "bush_foliage_placer" => Self::Blob {
                kind: BlobKind::Bush,
                base: base()?,
                height: height16(c)?,
            },
            "fancy_foliage_placer" => Self::Blob {
                kind: BlobKind::Fancy,
                base: base()?,
                height: height16(c)?,
            },
            "acacia_foliage_placer" => Self::Acacia(base()?),
            "dark_oak_foliage_placer" => Self::DarkOak(base()?),
            "cherry_foliage_placer" => Self::Cherry {
                base: base()?,
                height: IntProv::compile_in_range(c.req("height")?, 4, 16)?,
                wide_bottom_layer_hole_chance: chance(c, "wide_bottom_layer_hole_chance")?,
                corner_hole_chance: chance(c, "corner_hole_chance")?,
                hanging_leaves_chance: chance(c, "hanging_leaves_chance")?,
                hanging_leaves_extension_chance: chance(c, "hanging_leaves_extension_chance")?,
            },
            "jungle_foliage_placer" => Self::MegaJungle {
                base: base()?,
                height: height16(c)?,
            },
            "mega_pine_foliage_placer" => Self::MegaPine {
                base: base()?,
                crown_height: IntProv::compile_in_range(c.req("crown_height")?, 0, 24)?,
            },
            "pine_foliage_placer" => Self::Pine {
                base: base()?,
                height: IntProv::compile_in_range(c.req("height")?, 0, 24)?,
            },
            "spruce_foliage_placer" => Self::Spruce {
                base: base()?,
                trunk_height: IntProv::compile_in_range(c.req("trunk_height")?, 0, 24)?,
            },
            "poplar_foliage_placer" => Self::Poplar {
                base: base()?,
                height: IntProv::compile_in_range(c.req("height")?, 5, 16)?,
                side_hole_chance: chance(c, "side_hole_chance")?,
            },
            "random_spread_foliage_placer" => {
                let attempts = c.i32("leaf_placement_attempts")?;
                if !(0..=256).contains(&attempts) {
                    return Err(ExecError::Config("leaf_placement_attempts".into()));
                }
                Self::RandomSpread {
                    base: base()?,
                    foliage_height: IntProv::compile_in_range(c.req("foliage_height")?, 1, 512)?,
                    attempts,
                }
            }
            other => return Err(ExecError::Unsupported(format!("foliage placer {other}"))),
        })
    }

    fn base(&self) -> &FoliageBase {
        match self {
            Self::Blob { base, .. }
            | Self::Cherry { base, .. }
            | Self::MegaJungle { base, .. }
            | Self::MegaPine { base, .. }
            | Self::Pine { base, .. }
            | Self::Spruce { base, .. }
            | Self::Poplar { base, .. }
            | Self::RandomSpread { base, .. } => base,
            Self::Acacia(b) | Self::DarkOak(b) => b,
        }
    }

    /// `FoliagePlacer.foliageHeight(random, treeHeight, config)`.
    pub fn foliage_height<R: BitRandom>(&self, rng: &mut R, tree_height: i32) -> Res<i32> {
        match self {
            Self::Blob { height, .. } | Self::MegaJungle { height, .. } => Ok(*height),
            Self::Acacia(_) => Ok(0),
            Self::DarkOak(_) => Ok(4),
            Self::Cherry { height, .. } => height.sample(rng),
            Self::MegaPine { crown_height, .. } => crown_height.sample(rng),
            Self::Pine { height, .. } => height.sample(rng),
            Self::Spruce { trunk_height, .. } => Ok(4.max(tree_height.wrapping_sub(trunk_height.sample(rng)?))),
            Self::Poplar { height, .. } => height.sample(rng),
            Self::RandomSpread { foliage_height, .. } => foliage_height.sample(rng),
        }
    }

    /// `FoliagePlacer.foliageRadius(random, trunkHeight)`.
    pub fn foliage_radius<R: BitRandom>(&self, rng: &mut R, trunk_height: i32) -> Res<i32> {
        let r = self.base().radius.sample(rng)?;
        if let Self::Pine { .. } = self {
            // PineFoliagePlacer: super.foliageRadius + random.nextInt(max(trunkHeight + 1, 1))
            return Ok(r.wrapping_add(next_bounded(rng, trunk_height.wrapping_add(1).max(1))?));
        }
        Ok(r)
    }

    /// `FoliagePlacer.createFoliage` (public): the offset is drawn right before the placer body runs.
    pub fn create_foliage<R: BitRandom>(
        &self,
        p: &mut P<'_, R>,
        tree_height: i32,
        att: &Attach,
        foliage_height: i32,
        radius: i32,
    ) -> Res<()> {
        let offset = self.base().offset.sample(&mut *p.rng)?;
        let _ = tree_height;
        let dbl = att.double_trunk();
        match self {
            Self::Blob { kind, .. } => {
                let h = foliage_height.wrapping_add(att.foliage_height_offset);
                match kind {
                    BlobKind::Blob => {
                        let mut y = offset;
                        while y >= offset.wrapping_sub(h) {
                            let r = radius
                                .wrapping_add(att.radius_offset_xz)
                                .wrapping_sub(1)
                                .wrapping_sub(y / 2)
                                .max(0);
                            place_leaves_row(self, p, att.pos, r, y, dbl)?;
                            y = y.wrapping_sub(1);
                        }
                    }
                    BlobKind::Bush => {
                        let mut y = offset;
                        while y >= offset.wrapping_sub(h) {
                            let r = radius
                                .wrapping_add(att.radius_offset_xz)
                                .wrapping_sub(1)
                                .wrapping_sub(y);
                            place_leaves_row(self, p, att.pos, r, y, dbl)?;
                            y = y.wrapping_sub(1);
                        }
                    }
                    BlobKind::Fancy => {
                        let mut y = offset;
                        while y >= offset.wrapping_sub(foliage_height) {
                            let r = radius
                                .wrapping_add(i32::from(!(y == offset || y == offset.wrapping_sub(foliage_height))));
                            place_leaves_row(self, p, att.pos, r, y, dbl)?;
                            y = y.wrapping_sub(1);
                        }
                    }
                }
            }
            Self::Acacia(_) => {
                let top = att.pos.up(offset);
                let h = foliage_height.wrapping_add(att.foliage_height_offset);
                place_leaves_row(
                    self,
                    p,
                    top,
                    radius.wrapping_add(att.radius_offset_xz),
                    -1i32.wrapping_sub(h),
                    dbl,
                )?;
                place_leaves_row(self, p, top, radius.wrapping_sub(1), h.wrapping_neg(), dbl)?;
                place_leaves_row(
                    self,
                    p,
                    top,
                    radius.wrapping_add(att.radius_offset_xz).wrapping_sub(1),
                    0,
                    dbl,
                )?;
            }
            Self::DarkOak(_) => {
                let top = att.pos.up(offset);
                if dbl {
                    place_leaves_row(self, p, top, radius.wrapping_add(2), -1, dbl)?;
                    place_leaves_row(self, p, top, radius.wrapping_add(3), 0, dbl)?;
                    place_leaves_row(self, p, top, radius.wrapping_add(2), 1, dbl)?;
                    if p.rng.next_boolean() {
                        place_leaves_row(self, p, top, radius, 2, dbl)?;
                    }
                } else {
                    place_leaves_row(self, p, top, radius.wrapping_add(2), -1, dbl)?;
                    place_leaves_row(self, p, top, radius.wrapping_add(1), 0, dbl)?;
                }
            }
            Self::Cherry {
                hanging_leaves_chance,
                hanging_leaves_extension_chance,
                ..
            } => {
                let top = att.pos.up(offset);
                let r = radius.wrapping_add(att.radius_offset_xz).wrapping_sub(1);
                let h = foliage_height.wrapping_add(att.foliage_height_offset);
                place_leaves_row(self, p, top, r.wrapping_sub(2), h.wrapping_sub(3), dbl)?;
                place_leaves_row(self, p, top, r.wrapping_sub(1), h.wrapping_sub(4), dbl)?;
                let mut y = h.wrapping_sub(5);
                while y >= 0 {
                    place_leaves_row(self, p, top, r, y, dbl)?;
                    y -= 1;
                }
                place_leaves_row_hanging(
                    self,
                    p,
                    top,
                    r,
                    -1,
                    dbl,
                    *hanging_leaves_chance,
                    *hanging_leaves_extension_chance,
                )?;
                place_leaves_row_hanging(
                    self,
                    p,
                    top,
                    r.wrapping_sub(1),
                    -2,
                    dbl,
                    *hanging_leaves_chance,
                    *hanging_leaves_extension_chance,
                )?;
            }
            Self::MegaJungle { .. } => {
                let h = (if dbl {
                    foliage_height
                } else {
                    1i32.wrapping_add(next_bounded(&mut *p.rng, 2)?)
                })
                .wrapping_add(att.foliage_height_offset);
                let mut y = offset;
                while y >= offset.wrapping_sub(h) {
                    let r = radius
                        .wrapping_add(att.radius_offset_xz)
                        .wrapping_add(1)
                        .wrapping_sub(y);
                    place_leaves_row(self, p, att.pos, r, y, dbl)?;
                    y = y.wrapping_sub(1);
                }
            }
            Self::MegaPine { .. } => {
                let pos = att.pos;
                let mut prev = 0i32;
                let h = foliage_height.wrapping_add(att.foliage_height_offset);
                let mut y = pos.y.wrapping_sub(h).wrapping_add(offset);
                while y <= pos.y.wrapping_add(offset) {
                    let dy = pos.y.wrapping_sub(y);
                    let r = radius
                        .wrapping_add(att.radius_offset_xz)
                        .wrapping_add(mth::floor_f32(dy as f32 / h as f32 * 3.5f32));
                    let rr = if dy > 0 && r == prev && (y & 1) == 0 {
                        r.wrapping_add(1)
                    } else {
                        r
                    };
                    place_leaves_row(self, p, BlockPos::new(pos.x, y, pos.z), rr, 0, dbl)?;
                    prev = r;
                    y = y.wrapping_add(1);
                }
            }
            Self::Pine { .. } => {
                let mut r = 0i32;
                let h = foliage_height.wrapping_add(att.foliage_height_offset);
                let mut y = offset;
                while y >= offset.wrapping_sub(h) {
                    place_leaves_row(self, p, att.pos, r, y, dbl)?;
                    if r >= 1 && y == offset.wrapping_sub(h).wrapping_add(1) {
                        r -= 1;
                    } else if r < radius.wrapping_add(att.radius_offset_xz) {
                        r += 1;
                    }
                    y = y.wrapping_sub(1);
                }
            }
            Self::Spruce { .. } => {
                let mut r = next_bounded(&mut *p.rng, 2)?;
                let (mut a, mut b) = (1i32, 0i32);
                let h = foliage_height.wrapping_add(att.foliage_height_offset);
                let mut y = offset;
                while y >= h.wrapping_neg() {
                    place_leaves_row(self, p, att.pos, r, y, dbl)?;
                    if r >= a {
                        r = b;
                        b = 1;
                        a = a.wrapping_add(1).min(radius.wrapping_add(att.radius_offset_xz));
                    } else {
                        r += 1;
                    }
                    y = y.wrapping_sub(1);
                }
            }
            Self::Poplar { side_hole_chance, .. } => {
                let top = att.pos.up(offset);
                let r = radius.wrapping_add(att.radius_offset_xz).wrapping_sub(1);
                let flag = p.rng.next_boolean();
                let fh = foliage_height.wrapping_add(att.foliage_height_offset);
                let row = |p: &mut P<'_, R>, radius: i32, y: i32| {
                    poplar_row(p, top, radius, y, dbl, fh, flag, *side_hole_chance)
                };
                row(p, r.wrapping_sub(2), fh.wrapping_sub(1))?;
                row(p, r.wrapping_sub(1), fh.wrapping_sub(2))?;
                row(p, r.wrapping_sub(1), fh.wrapping_sub(3))?;
                let mut y = fh.wrapping_sub(4);
                while y >= 1 {
                    row(p, r, y)?;
                    y -= 1;
                }
                poplar_logs(p, top, r, fh.wrapping_sub(4), dbl, fh, flag)?;
                row(p, r.wrapping_sub(1), 0)?;
                row(p, mth::clamp_i32(r.wrapping_sub(2), 1, 2), -1)?;
            }
            Self::RandomSpread { .. } => {
                for _ in 0..self.spread_attempts() {
                    let dx = next_bounded(&mut *p.rng, radius)?.wrapping_sub(next_bounded(&mut *p.rng, radius)?);
                    let dy = next_bounded(&mut *p.rng, foliage_height)?
                        .wrapping_sub(next_bounded(&mut *p.rng, foliage_height)?);
                    let dz = next_bounded(&mut *p.rng, radius)?.wrapping_sub(next_bounded(&mut *p.rng, radius)?);
                    try_place_leaf(p, att.pos.offset(dx, dy, dz))?;
                }
            }
        }
        Ok(())
    }

    fn spread_attempts(&self) -> i32 {
        match self {
            Self::RandomSpread { attempts, .. } => *attempts,
            _ => 0,
        }
    }

    /// `FoliagePlacer.shouldSkipLocation(random, dx, dy, dz, radius, doubleTrunk)` (the placers that use the common
    /// row placer; the poplar placer has its own rows).
    fn should_skip_location<R: BitRandom>(
        &self,
        rng: &mut R,
        dx: i32,
        dy: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> Res<bool> {
        match self {
            Self::Blob { kind, .. } => match kind {
                BlobKind::Blob => Ok(dx == radius
                    && dz == radius
                    && ((mutant("foliage-blob-skip-draw-order") && dy == 0) || next_bounded(rng, 2)? == 0 || dy == 0)),
                BlobKind::Bush => Ok(dx == radius && dz == radius && next_bounded(rng, 2)? == 0),
                BlobKind::Fancy => {
                    let a = mth::square_f32(dx as f32 + 0.5f32);
                    let b = mth::square_f32(dz as f32 + 0.5f32);
                    Ok(a + b
                        > radius.wrapping_mul(radius) as f32
                            + if mutant("foliage-fancy-skip-bound") { 0.5 } else { 0.0 })
                }
            },
            Self::Acacia(_) => Ok(if dy == 0 {
                ((dx > 1 || dz > 1) && !mutant("foliage-acacia-skip-and") || dx > 1 && dz > 1) && dx != 0 && dz != 0
            } else {
                dx == radius && dz == radius && radius > 0
            }),
            Self::DarkOak(_) => {
                if dy == -1 && (!double_trunk || mutant("foliage-dark-oak-double-trunk-ignored")) {
                    Ok(dx == radius && dz == radius)
                } else if dy == 1 {
                    Ok(dx.wrapping_add(dz) > radius.wrapping_mul(2).wrapping_sub(2))
                } else {
                    Ok(false)
                }
            }
            Self::Cherry {
                wide_bottom_layer_hole_chance,
                corner_hole_chance,
                ..
            } => {
                if dy == -1 && (dx == radius || dz == radius) && rng.next_float() < *wide_bottom_layer_hole_chance {
                    return Ok(true);
                }
                let corner = dx == radius && dz == radius;
                let wide = radius > 2;
                if wide {
                    Ok(corner
                        || (dx.wrapping_add(dz)
                            > radius
                                .wrapping_mul(2)
                                .wrapping_sub(if mutant("foliage-cherry-wide-corner") { 1 } else { 2 })
                            && rng.next_float() < *corner_hole_chance))
                } else {
                    Ok(corner && rng.next_float() < *corner_hole_chance)
                }
            }
            Self::MegaJungle { .. } | Self::MegaPine { .. } => Ok(dx.wrapping_add(dz)
                >= if mutant("foliage-mega-skip-bound") { 8 } else { 7 }
                || dx.wrapping_mul(dx).wrapping_add(dz.wrapping_mul(dz)) > radius.wrapping_mul(radius)),
            Self::Pine { .. } | Self::Spruce { .. } => {
                Ok(dx == radius && dz == radius && (radius > 0 || mutant("foliage-pine-skip-radius-zero")))
            }
            Self::RandomSpread { .. } => Ok(false),
            Self::Poplar { .. } => Err(ExecError::Unsupported("poplar rows need more context".into())),
        }
    }

    /// `FoliagePlacer.shouldSkipLocationSigned`, with the dark oak override.
    fn should_skip_signed<R: BitRandom>(
        &self,
        rng: &mut R,
        dx: i32,
        dy: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> Res<bool> {
        if let Self::DarkOak(_) = self {
            if dy == 0
                && double_trunk
                && (dx == radius.wrapping_neg() || dx >= radius)
                && (dz == radius.wrapping_neg() || dz >= radius)
            {
                return Ok(true);
            }
        }
        let (ax, az) = if double_trunk {
            (
                dx.wrapping_abs().min(
                    dx.wrapping_sub(if mutant("foliage-double-trunk-abs") { 2 } else { 1 })
                        .wrapping_abs(),
                ),
                dz.wrapping_abs().min(dz.wrapping_sub(1).wrapping_abs()),
            )
        } else {
            (dx.wrapping_abs(), dz.wrapping_abs())
        };
        self.should_skip_location(rng, ax, dy, az, radius, double_trunk)
    }
}

/// `FoliagePlacer.placeLeavesRow(level, setter, random, tree, pos, radius, y, doubleTrunk)`.
pub fn place_leaves_row<R: BitRandom>(
    f: &Foliage,
    p: &mut P<'_, R>,
    center: BlockPos,
    radius: i32,
    y: i32,
    double_trunk: bool,
) -> Res<()> {
    let extra = if mutant("foliage-row-double-trunk-extra") {
        0
    } else {
        i32::from(double_trunk)
    };
    let mut dx = radius.wrapping_neg();
    while dx <= radius.wrapping_add(extra) {
        let mut dz = radius.wrapping_neg();
        while dz <= radius.wrapping_add(extra) {
            if !f.should_skip_signed(&mut *p.rng, dx, y, dz, radius, double_trunk)? {
                try_place_leaf(p, center.offset(dx, y, dz))?;
            }
            dz += 1;
        }
        dx += 1;
    }
    Ok(())
}

/// `FoliagePlacer.placeLeavesRowWithHangingLeavesBelow`.
#[allow(clippy::too_many_arguments)]
fn place_leaves_row_hanging<R: BitRandom>(
    f: &Foliage,
    p: &mut P<'_, R>,
    center: BlockPos,
    radius: i32,
    y: i32,
    double_trunk: bool,
    chance: f32,
    extension_chance: f32,
) -> Res<()> {
    place_leaves_row(f, p, center, radius, y, double_trunk)?;
    let extra = i32::from(double_trunk);
    let below = center.below();
    for dir in Plane::Horizontal.directions() {
        let cw = dir.clockwise(crate::features::dir::Axis::Y);
        let positive = matches!(cw.axis_direction(), crate::features::dir::AxisDirection::Positive);
        let off = if positive { radius.wrapping_add(extra) } else { radius };
        let step = |pos: BlockPos, d: Direction, n: i32| -> BlockPos {
            pos.offset(
                d.step().x.wrapping_mul(n),
                d.step().y.wrapping_mul(n),
                d.step().z.wrapping_mul(n),
            )
        };
        let mut cur = step(
            step(center.offset(0, y.wrapping_sub(1), 0), cw, off),
            *dir,
            radius.wrapping_neg(),
        );
        let mut k = radius.wrapping_neg();
        while k < radius.wrapping_add(extra) {
            let is_set = p.foliage_is_set(cur.up(1));
            if is_set && try_place_extension(p, chance, below, cur)? {
                let lower = cur.down(1);
                try_place_extension(p, extension_chance, below, lower)?;
            }
            k += 1;
            cur = cur.relative(*dir);
        }
    }
    Ok(())
}

/// `FoliagePlacer.tryPlaceExtension`.
fn try_place_extension<R: BitRandom>(p: &mut P<'_, R>, chance: f32, below: BlockPos, pos: BlockPos) -> Res<bool> {
    let manhattan = pos.x.wrapping_sub(below.x).wrapping_abs()
        + pos.y.wrapping_sub(below.y).wrapping_abs()
        + pos.z.wrapping_sub(below.z).wrapping_abs();
    if manhattan >= if mutant("foliage-extension-manhattan") { 8 } else { 7 } {
        return Ok(false);
    }
    if p.rng.next_float() > chance && !mutant("foliage-extension-chance-ignored") {
        return Ok(false);
    }
    try_place_leaf(p, pos)
}

/// `FoliagePlacer.tryPlaceLeaf`.
pub fn try_place_leaf<R: BitRandom>(p: &mut P<'_, R>, pos: BlockPos) -> Res<bool> {
    let env = p.lv.env();
    let existing = p.lv.state_id(pos)?;
    if (shared::bool_prop(env, existing, "persistent", false) && !mutant("tree-persistent-ignored"))
        || !p.lv.valid_tree_pos(pos)?
    {
        return Ok(false);
    }
    let cfg = p.cfg;
    let mut state = cfg.foliage_provider.state(&p.lv, &mut *p.rng, pos)?;
    if shared::has_prop(env, state, "waterlogged") && !mutant("tree-waterlogged-ignored") {
        let info = p.lv.info(pos)?;
        let source_water = cfg.sh.water != 0 && info.fluid == cfg.sh.water;
        state = shared::with_prop(env, state, "waterlogged", if source_water { "true" } else { "false" })?;
    }
    p.put(SetKind::Foliage, pos, state)?;
    Ok(true)
}

// ---------------------------------------------------------------------------------------------------- poplar

fn rhombus_partial(foliage_height: i32, dy: i32) -> bool {
    foliage_height.wrapping_sub(1) == dy || foliage_height.wrapping_sub(2) == dy
}

fn left_lower_or_right_top(a: i32, b: i32) -> bool {
    (a > 0 && b < 0) || (b > 0 && a < 0)
}

fn left_top_or_right_lower(a: i32, b: i32) -> bool {
    (a > 0 && b > 0) || (b < 0 && a < 0)
}

fn corner_cut(dx: i32, dz: i32, radius: i32, partial: bool, flag: bool) -> i32 {
    let corner = if flag {
        left_top_or_right_lower(dx, dz)
    } else {
        left_lower_or_right_top(dx, dz)
    };
    if corner {
        radius.wrapping_sub(1)
    } else if partial {
        radius.wrapping_add(1)
    } else {
        radius
    }
}

fn within_rhombus(radius: i32, adx: i32, adz: i32, cut: i32, hole: i32) -> bool {
    adx.wrapping_add(adz) <= radius.wrapping_mul(2).wrapping_sub(cut.wrapping_add(hole))
}

/// `PoplarFoliagePlacer.placeLeavesRow` (private, ten arguments).
#[allow(clippy::too_many_arguments)]
fn poplar_row<R: BitRandom>(
    p: &mut P<'_, R>,
    center: BlockPos,
    radius: i32,
    y: i32,
    dbl: bool,
    fh: i32,
    flag: bool,
    side_hole_chance: f32,
) -> Res<()> {
    let extra = i32::from(dbl);
    let mut dx = radius.wrapping_neg();
    while dx <= radius.wrapping_add(extra) {
        let mut dz = radius.wrapping_neg();
        while dz <= radius.wrapping_add(extra) {
            // shouldSkipLocation(random, dx, dy, dz, radius, doubleTrunk, foliageHeight, flag)
            let partial = rhombus_partial(fh, y);
            let cut = corner_cut(dx, dz, radius, partial, flag);
            let (adx, adz) = (dx.wrapping_abs(), dz.wrapping_abs());
            let on_edge = adx == radius || adz == radius;
            let skip = if partial && on_edge {
                true
            } else {
                let hole = p.rng.next_float() <= side_hole_chance;
                !within_rhombus(radius, adx, adz, cut, i32::from(hole))
            };
            if !skip {
                try_place_leaf(p, center.offset(dx, y, dz))?;
            }
            dz += 1;
        }
        dx += 1;
    }
    Ok(())
}

/// `PoplarFoliagePlacer.replaceLeavesWithLog`.
fn poplar_logs<R: BitRandom>(
    p: &mut P<'_, R>,
    top: BlockPos,
    radius: i32,
    y: i32,
    dbl: bool,
    fh: i32,
    flag: bool,
) -> Res<()> {
    let extra = i32::from(dbl);
    let mut dx = radius.wrapping_neg();
    while dx <= radius.wrapping_add(extra) {
        let mut dz = radius.wrapping_neg();
        while dz <= radius.wrapping_add(extra) {
            let (adz, adx) = (dz.wrapping_abs(), dx.wrapping_abs());
            let partial = rhombus_partial(fh, y);
            let cut = corner_cut(dx, dz, radius, partial, flag);
            if within_rhombus(radius, adx, adz, cut, 2)
                && ((adz == 0 && radius.wrapping_sub(adx) >= 4) || (adx == 0 && radius.wrapping_sub(adz) >= 4))
            {
                let pos = top.offset(dx, y, dz);
                let axis = if adz == 0 { "x" } else { "z" };
                try_place_log(p, pos, axis)?;
            }
            dz += 1;
        }
        dx += 1;
    }
    Ok(())
}

/// `PoplarFoliagePlacer.tryPlaceLog`: only where the block equals the foliage provider's state.
fn try_place_log<R: BitRandom>(p: &mut P<'_, R>, pos: BlockPos, axis: &str) -> Res<()> {
    let cfg = p.cfg;
    let current = p.lv.state_id(pos)?;
    let want = cfg.foliage_provider.state(&p.lv, &mut *p.rng, pos)?;
    if current == want {
        let env = p.lv.env();
        let log: StateId = cfg.trunk_provider.state(&p.lv, &mut *p.rng, pos)?;
        let log = if shared::has_prop(env, log, "axis") {
            shared::with_prop(env, log, "axis", axis)?
        } else {
            log
        };
        p.put(SetKind::Foliage, pos, log)?;
    }
    Ok(())
}
