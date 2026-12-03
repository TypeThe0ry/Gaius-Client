//! mirror-of: net.minecraft.core.Vec3i
//! mirror-of: net.minecraft.core.BlockPos
//! mirror-of: net.minecraft.core.SectionPos
//! mirror-of: net.minecraft.world.level.ChunkPos

use crate::features::mth::get_seed;
use crate::java::{block_pos_as_long, block_pos_x, block_pos_y, block_pos_z};
use crate::java::{max_f64, min_f64};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, Default, Eq)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const ZERO: Self = Self::new(0, 0, 0);

    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub fn as_long(self) -> i64 {
        block_pos_as_long(self.x, self.y, self.z)
    }

    pub fn of(packed: i64) -> Self {
        Self::new(block_pos_x(packed), block_pos_y(packed), block_pos_z(packed))
    }

    pub const fn offset(self, x: i32, y: i32, z: i32) -> Self {
        Self::new(self.x.wrapping_add(x), self.y.wrapping_add(y), self.z.wrapping_add(z))
    }

    pub const fn above(self) -> Self {
        self.offset(0, 1, 0)
    }
    pub const fn below(self) -> Self {
        self.offset(0, -1, 0)
    }
    pub const fn relative(self, direction: crate::features::dir::Direction) -> Self {
        let step = direction.step();
        self.offset(step.x, step.y, step.z)
    }

    pub fn dist_sqr(self, other: Self) -> f64 {
        let dx = (other.x as f64) - self.x as f64;
        let dy = (other.y as f64) - self.y as f64;
        let dz = (other.z as f64) - self.z as f64;
        dx * dx + dy * dy + dz * dz
    }

    pub fn closest_direction(self, x: f64, y: f64, z: f64) -> crate::features::dir::Direction {
        crate::features::dir::Direction::closest(x, y, z)
    }

    pub fn chunk_pos(self) -> ChunkPos {
        ChunkPos::new(self.x >> 4, self.z >> 4)
    }
    pub fn section_pos(self) -> SectionPos {
        SectionPos::new(self.x >> 4, self.y >> 4, self.z >> 4)
    }
    pub fn seed(self) -> i64 {
        get_seed(self.x, self.y, self.z)
    }
}

impl PartialEq for BlockPos {
    fn eq(&self, other: &Self) -> bool {
        self.x == other.x && self.y == other.y && self.z == other.z
    }
}

impl Hash for BlockPos {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let hash = (self.y.wrapping_add(self.z.wrapping_mul(31)))
            .wrapping_mul(31)
            .wrapping_add(self.x);
        state.write_i32(hash);
    }
}

impl Ord for BlockPos {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.y, self.z, self.x).cmp(&(other.y, other.z, other.x))
    }
}
impl PartialOrd for BlockPos {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}
impl ChunkPos {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
    pub const fn min_block_x(self) -> i32 {
        self.x.wrapping_mul(16)
    }
    pub const fn min_block_z(self) -> i32 {
        self.z.wrapping_mul(16)
    }
    pub const fn max_block_x(self) -> i32 {
        self.min_block_x().wrapping_add(15)
    }
    pub const fn max_block_z(self) -> i32 {
        self.min_block_z().wrapping_add(15)
    }
    pub const fn middle_block_x(self) -> i32 {
        self.min_block_x().wrapping_add(8)
    }
    pub const fn middle_block_z(self) -> i32 {
        self.min_block_z().wrapping_add(8)
    }
    pub const fn as_long(self) -> i64 {
        (self.x as i64 & 0xffff_ffff) | ((self.z as i64 & 0xffff_ffff) << 32)
    }
    pub const fn of(packed: i64) -> Self {
        Self::new(packed as i32, (packed >> 32) as i32)
    }
    pub const fn block_to_chunk(block: i32) -> i32 {
        block >> 4
    }
    pub const fn block_to_section(block: i32) -> i32 {
        block >> 4
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl SectionPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
    pub const fn from_block_pos(pos: BlockPos) -> Self {
        Self::new(pos.x >> 4, pos.y >> 4, pos.z >> 4)
    }
    pub const fn from_chunk_pos(pos: ChunkPos, section_y: i32) -> Self {
        Self::new(pos.x, section_y, pos.z)
    }
    pub const fn min_block_x(self) -> i32 {
        self.x << 4
    }
    pub const fn min_block_y(self) -> i32 {
        self.y << 4
    }
    pub const fn min_block_z(self) -> i32 {
        self.z << 4
    }
    pub const fn block_to_section_coord(block: i32) -> i32 {
        block >> 4
    }
    pub const fn section_to_block_coord(section: i32) -> i32 {
        section << 4
    }
    pub const fn section_relative(block: i32) -> i32 {
        block & 15
    }
    pub const fn chunk(self) -> ChunkPos {
        ChunkPos::new(self.x, self.z)
    }
    pub const fn origin(self) -> BlockPos {
        BlockPos::new(self.x << 4, self.y << 4, self.z << 4)
    }
    pub const fn as_long(self) -> i64 {
        ((self.x as i64 & 0x3fffff) << 42) | ((self.z as i64 & 0x3fffff) << 20) | (self.y as i64 & 0xfffff)
    }
}

pub fn between_closed(a: BlockPos, b: BlockPos) -> [f64; 3] {
    [
        min_f64(a.x as f64, b.x as f64),
        min_f64(a.y as f64, b.y as f64),
        min_f64(a.z as f64, b.z as f64),
    ]
}

pub fn between_center(a: BlockPos, b: BlockPos) -> [f64; 3] {
    [
        (min_f64(a.x as f64, b.x as f64) + max_f64(a.x as f64, b.x as f64)) * 0.5,
        (min_f64(a.y as f64, b.y as f64) + max_f64(a.y as f64, b.y as f64)) * 0.5,
        (min_f64(a.z as f64, b.z as f64) + max_f64(a.z as f64, b.z as f64)) * 0.5,
    ]
}

pub const fn floor_block_to_chunk(block: i32) -> i32 {
    block >> 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_block_and_chunk_coordinates_round_trip() {
        for pos in [
            BlockPos::ZERO,
            BlockPos::new(-30_000_000, -64, 29_999_999),
            BlockPos::new(123, 319, -456),
        ] {
            assert_eq!(BlockPos::of(pos.as_long()), pos);
        }
        let chunk = ChunkPos::new(-7, 12);
        assert_eq!(ChunkPos::of(chunk.as_long()), chunk);
        assert_eq!(chunk.middle_block_x(), -104);
    }

    #[test]
    fn position_hash_and_section_conversions() {
        let pos = BlockPos::new(3, 4, 5);
        let expected = (4 + 5 * 31) * 31 + 3;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        pos.hash(&mut hasher);
        let mut expected_hasher = std::collections::hash_map::DefaultHasher::new();
        expected_hasher.write_i32(expected);
        assert_eq!(hasher.finish(), expected_hasher.finish());
        assert_eq!(BlockPos::new(-1, -17, 16).section_pos(), SectionPos::new(-1, -2, 1));
        assert_eq!(BlockPos::new(-1, -17, 16).chunk_pos(), ChunkPos::new(-1, 1));
    }
}
