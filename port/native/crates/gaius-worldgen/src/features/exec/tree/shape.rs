//! The voxel shape of a placed tree and the shape updates along its faces: `BitSetDiscreteVoxelShape`,
//! `DiscreteVoxelShape.forAllFaces` and `StructureTemplate.updateShapeAtEdge`.
//!
// mirror-of: net.minecraft.world.phys.shapes.DiscreteVoxelShape
// mirror-of: net.minecraft.world.phys.shapes.BitSetDiscreteVoxelShape
// mirror-of: net.minecraft.core.AxisCycle
// mirror-of: net.minecraft.world.level.levelgen.structure.templatesystem.StructureTemplate

use super::place::{shape_edge_flags, P};
use super::update::update_shape;
use crate::features::dir::Direction;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;
use crate::features::random::BitRandom;

/// The `BitSetDiscreteVoxelShape` over a tree's bounding box (`BoundingBox.encapsulatingPositions`).
#[derive(Clone, Debug)]
pub struct Shape {
    min: [i32; 3],
    size: [usize; 3],
    bits: Vec<u64>,
}

impl Shape {
    /// `bounds` = `[minX, minY, minZ, maxX, maxY, maxZ]`.
    pub fn new(bounds: &[i32; 6]) -> Res<Self> {
        let span = |lo: i32, hi: i32| -> Res<usize> {
            usize::try_from(i64::from(hi) - i64::from(lo) + 1)
                .ok()
                .filter(|n| *n <= 1 << 12)
                .ok_or(ExecError::Budget("tree bounding box"))
        };
        let size = [
            span(bounds[0], bounds[3])?,
            span(bounds[1], bounds[4])?,
            span(bounds[2], bounds[5])?,
        ];
        let total = size[0] * size[1] * size[2];
        if total > 1 << 24 {
            return Err(ExecError::Budget("tree bounding box"));
        }
        Ok(Self {
            min: [bounds[0], bounds[1], bounds[2]],
            size,
            bits: vec![0; total.div_ceil(64)],
        })
    }

    pub fn min(&self) -> [i32; 3] {
        self.min
    }

    /// `BoundingBox.isInside(pos)`.
    #[inline]
    pub fn inside(&self, p: BlockPos) -> bool {
        self.local(p).is_some()
    }

    #[inline]
    fn local(&self, p: BlockPos) -> Option<usize> {
        let dx = i64::from(p.x) - i64::from(self.min[0]);
        let dy = i64::from(p.y) - i64::from(self.min[1]);
        let dz = i64::from(p.z) - i64::from(self.min[2]);
        if dx < 0 || dy < 0 || dz < 0 {
            return None;
        }
        let (x, y, z) = (dx as usize, dy as usize, dz as usize);
        if x >= self.size[0] || y >= self.size[1] || z >= self.size[2] {
            return None;
        }
        Some((x * self.size[1] + y) * self.size[2] + z)
    }

    /// `DiscreteVoxelShape.fill(x, y, z)` (the position is inside the box).
    #[inline]
    pub fn fill(&mut self, p: BlockPos) {
        if let Some(i) = self.local(p) {
            self.bits[i / 64] |= 1 << (i % 64);
        }
    }

    #[inline]
    pub fn is_full(&self, p: BlockPos) -> bool {
        self.local(p).is_some_and(|i| self.bits[i / 64] & (1 << (i % 64)) != 0)
    }

    fn is_full_xyz(&self, x: usize, y: usize, z: usize) -> bool {
        let i = (x * self.size[1] + y) * self.size[2] + z;
        self.bits[i / 64] & (1 << (i % 64)) != 0
    }

    /// `DiscreteVoxelShape.forAllFaces`: faces between a full voxel and an empty (or outside) one, per axis in the
    /// order NONE (z faces), FORWARD (y faces), BACKWARD (x faces); `consume(direction, x, y, z)` gets the voxel
    /// coordinates of the full voxel the face belongs to.
    pub fn for_all_faces(&self, mut consume: impl FnMut(Direction, i32, i32, i32) -> Res<()>) -> Res<()> {
        for cycle in 0..3 {
            self.for_all_axis_faces(cycle, &mut consume)?;
        }
        Ok(())
    }

    fn for_all_axis_faces(
        &self,
        cycle: usize,
        consume: &mut impl FnMut(Direction, i32, i32, i32) -> Res<()>,
    ) -> Res<()> {
        // AxisCycle.NONE / FORWARD / BACKWARD; `inverse` maps the loop coordinates (a, b, c) to voxel coordinates
        // through inverse.cycle(a, b, c, axis) = axis.choose(...): NONE (a,b,c), FORWARD's inverse BACKWARD, ...
        let (size_a, size_b, size_c, neg, pos): (usize, usize, usize, Direction, Direction) = match cycle {
            0 => (
                self.size[0],
                self.size[1],
                self.size[2],
                Direction::North,
                Direction::South,
            ),
            1 => (
                // AxisCycle.FORWARD: inverse = BACKWARD; inverse.cycle(X) = Z... see `to_xyz`
                self.size[2],
                self.size[0],
                self.size[1],
                Direction::Down,
                Direction::Up,
            ),
            _ => (
                self.size[1],
                self.size[2],
                self.size[0],
                Direction::West,
                Direction::East,
            ),
        };
        let to_xyz = |a: usize, b: usize, c: usize| -> (usize, usize, usize) {
            match cycle {
                0 => (a, b, c),
                // FORWARD: inverse = BACKWARD whose cycle(x,y,z,axis) = axis.choose(y, z, x): xyz = (b, c, a)
                1 => {
                    if mutant("shape-axis-cycle-forward") {
                        (c, b, a)
                    } else {
                        (b, c, a)
                    }
                }
                // BACKWARD: inverse = FORWARD whose cycle(x,y,z,axis) = axis.choose(z, x, y): xyz = (c, a, b)
                _ => (c, a, b),
            }
        };
        for a in 0..size_a {
            for b in 0..size_b {
                let mut was_full = false;
                for c in 0..=size_c {
                    let full = c != size_c && {
                        let (x, y, z) = to_xyz(a, b, c);
                        self.is_full_xyz(x, y, z)
                    };
                    if !was_full && full {
                        let (x, y, z) = to_xyz(a, b, c);
                        consume(neg, x as i32, y as i32, z as i32)?;
                    }
                    if was_full && !full {
                        let (x, y, z) = to_xyz(a, b, c - 1);
                        consume(pos, x as i32, y as i32, z as i32)?;
                    }
                    was_full = full;
                }
            }
        }
        Ok(())
    }
}

/// `StructureTemplate.updateShapeAtEdge(level, 3, shape, minX, minY, minZ)`: for every face of the shape the full
/// voxel's block and its neighbour get `updateShape` calls; a changed state is written with `flags & -2` = 2.
pub fn update_shape_at_edge<R: BitRandom>(p: &mut P<'_, R>, shape: &Shape) -> Res<()> {
    let min = shape.min();
    let mut faces: Vec<(Direction, BlockPos)> = Vec::new();
    shape.for_all_faces(|dir, x, y, z| {
        faces.push((dir, BlockPos::new(min[0] + x, min[1] + y, min[2] + z)));
        Ok(())
    })?;
    for (dir, pos) in faces {
        let neighbor = pos.relative(dir);
        let s1 = p.lv.state_id(pos)?;
        let s2 = p.lv.state_id(neighbor)?;
        let n1 = update_shape(p, s1, dir, neighbor, s2, pos)?;
        if n1 != s1 {
            p.lv.f.set_block(&*p.rng, pos, n1, shape_edge_flags())?;
        }
        let n2 = update_shape(
            p,
            s2,
            dir.opposite(),
            pos,
            if mutant("shape-edge-uses-old-state") { s1 } else { n1 },
            neighbor,
        )?;
        if n2 != s2 {
            p.lv.f.set_block(&*p.rng, neighbor, n2, shape_edge_flags())?;
        }
    }
    let _ = p.lv.f.world.min_y();
    Ok(())
}
