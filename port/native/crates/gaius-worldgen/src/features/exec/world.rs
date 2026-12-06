//! The world the placement and write stages see: a nine-chunk window decoded from an `FSN1` frame, readable with the
//! `WorldGenRegion` semantics and writable with the semantics of the two vanilla write paths.
//!
// mirror-of: net.minecraft.server.level.WorldGenRegion
// mirror-of: net.minecraft.world.level.chunk.ProtoChunk
// mirror-of: net.minecraft.world.level.chunk.LevelChunkSection
// mirror-of: net.minecraft.world.level.chunk.BulkSectionAccess
// mirror-of: net.minecraft.world.level.levelgen.Heightmap
// mirror-of: net.minecraft.world.level.biome.BiomeManager
// mirror-of: net.minecraft.world.ticks.ProtoChunkTicks
//!
//! Reads (WorldGenRegion at the FEATURES status): confined to the 3x3 chunk window, anything outside is an error
//! (vanilla throws); outside the build height `getBlockState` is void air; a section holding only air (no non-air
//! voxel: `LevelChunkSection.hasOnlyAir`) reads plain air through the region but keeps its raw voxels for the direct
//! section path; `getHeight` returns the stored heightmap as it is (the `*_WG` maps are stale by design) and only primes
//! a map that is absent; biomes come from the stored quart containers through `BiomeManager`'s zoom.
//!
//! Writes: [`SnapshotWorld::region_set_block`] is `WorldGenRegion.setBlock` over `ProtoChunk.setBlockState` (heightmap
//! update of the types the persisted status finishes, block entity dummy marker, post-processing mark, POI call log) and
//! [`SnapshotWorld::section_set_state`] is the direct `LevelChunkSection.setBlockState` of `OreFeature` (no side
//! effect at all). Both track what changed against the frame so that the diff can be encoded, and both feed the write
//! trace that mirrors `FeaturesTrace263`.
//!
//! The mutable state lives behind a `RefCell` so that placement (`&dyn WorldView`) and feature writes share one world;
//! every method borrows for the duration of one leaf operation and never calls back out.

use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::sync::Arc;

use super::blockfacts::{flag, WorldTables};
use super::driver::KERNEL_FROM_STEP;
use super::env::{ExecEnv, StateId};
use super::{ExecError, Res, HM_COUNT};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;

pub const SNAPSHOT_MAGIC: u32 = 0x314e_5346;
const WINDOW: i32 = 48;
pub(super) const SECTION: usize = 4096;
const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;
const ANCIENT_CITY_SUFFIX_FROM: usize = 8;
const STRUCTURE_REFERENCE_RADIUS: i32 = 8;
const STRUCTURE_REFERENCE_DIAMETER: usize = (2 * STRUCTURE_REFERENCE_RADIUS + 1) as usize;
const MAX_STRUCTURE_STARTS: usize = STRUCTURE_REFERENCE_DIAMETER * STRUCTURE_REFERENCE_DIAMETER;
const MAX_STRUCTURE_PIECES: usize = 16_384;
const FLAG_GENERATE_STRUCTURES: u8 = 1;
const FLAG_LIGHT_REPLAY: u8 = 2;
const FLAG_LIGHT_REPLAY_FEATURES: u8 = 4;
pub(super) const NO_DENSE: u32 = u32::MAX;
/// The first persisted status whose `heightmapsAfter` is the final set (`terrain`).
const FIRST_FINAL_STATUS: u8 = 4;
/// Number of chunk statuses of 26.3 (`empty` .. `full`).
const STATUS_COUNT: u8 = 10;
/// `FEATURES`: a neighbour at this status may advance to `INITIALIZE_LIGHT` (radius 0) while center is in-flight.
pub(super) const STATUS_FEATURES: u8 = 5;
/// `INITIALIZE_LIGHT`: a chunk at or after it would run the light engine on writes (the handoff declines those).
pub(super) const STATUS_INITIALIZE_LIGHT: u8 = 6;

pub trait WorldView {
    fn min_y(&self) -> i32;
    /// The level height (`LevelHeightAccessor.getHeight`), 384 for the overworld.
    fn height(&self) -> i32;
    fn sea_level(&self) -> i32;
    /// `getBlockState(pos)` as a global state id; void air outside the build height.
    fn state_id(&self, pos: BlockPos) -> Res<StateId>;
    /// `getHeight(type, x, z)` (`WorldGenRegion`): the first available y of the column in the given heightmap.
    fn heightmap(&self, kind: u8, x: i32, z: i32) -> Res<i32>;
    /// `getBiome(pos)`: the global biome id of the zoomed quart.
    fn biome(&self, pos: BlockPos) -> Res<u32>;
}

/// Heightmap type from the name used in the data (`Heightmap.Types` constant name).
pub fn heightmap_kind(name: &str) -> Res<u8> {
    Ok(match name {
        "WORLD_SURFACE_WG" => super::HM_WORLD_SURFACE_WG,
        "WORLD_SURFACE" => super::HM_WORLD_SURFACE,
        "OCEAN_FLOOR_WG" => super::HM_OCEAN_FLOOR_WG,
        "OCEAN_FLOOR" => super::HM_OCEAN_FLOOR,
        "MOTION_BLOCKING" => super::HM_MOTION_BLOCKING,
        "MOTION_BLOCKING_NO_LEAVES" => super::HM_MOTION_BLOCKING_NO_LEAVES,
        other => return Err(ExecError::Config(format!("unknown heightmap type {other}"))),
    })
}

/// `TickPriority.NORMAL` (ordinal): the priority `LevelAccessor.createTick` gives scheduled ticks.
pub const PRIORITY_NORMAL: u8 = 3;

/// Kind of a scheduled tick list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickKind {
    Block,
    Fluid,
}

/// One scheduled tick as the diff carries it (a proto chunk keeps neither delay nor sub-tick order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    /// Registry id of the block or fluid.
    pub id: u32,
    pub pos: BlockPos,
    pub priority: u8,
}

/// A block entity operation in call order (`ScratchChunk` of the handoff).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeOp {
    /// `setBlockEntityNbt` of the dummy marker `{x, y, z, id: "DUMMY"}`.
    SetDummy(BlockPos),
    /// `removeBlockEntity`.
    Remove(BlockPos),
    /// `setBlockEntity` of a `BeehiveBlockEntity` that stores `n` bees (WorldGenRegion.getBlockEntity creates the block
    /// entity from the dummy marker; the tree decorator then stores its bees): the diff carries the entity's full NBT.
    Beehive { pos: BlockPos, n: u8, ticks: [i32; 3] },
}

/// One `ServerLevel.updatePOIOnBlockStateChange(pos, old, new)` call whose states involve a point of interest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoiEvent {
    pub pos: BlockPos,
    pub old: StateId,
    pub new: StateId,
}

/// One block write as the JVM trace sees it (`FeaturesTrace263.write`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteEvent {
    pub pos: BlockPos,
    pub state: StateId,
    pub flags: i32,
    /// Draws of the feature segment made before this write (see [`SnapshotWorld::set_clock`]).
    pub at_draw: u64,
}

/// Count and chained hash of the block writes of one feature segment, optionally every event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteTrace {
    pub count: u64,
    pub hash: u64,
    pub events: Option<Vec<WriteEvent>>,
}

const WRITE_HASH_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const WRITE_HASH_PRIME: u64 = 0x100_0000_01b3;

impl WriteTrace {
    fn new(events: bool) -> Self {
        Self {
            count: 0,
            hash: WRITE_HASH_OFFSET,
            events: events.then(Vec::new),
        }
    }

    /// `FeaturesTrace263.write`: `(h ^ (((x * 31 + y) * 31 + z) * 0x9e3779b97f4a7c15) ^ stateId) * prime`.
    fn record(&mut self, pos: BlockPos, state: StateId, flags: i32, at_draw: u64) {
        self.count += 1;
        let mixed = (i64::from(pos.x).wrapping_mul(31).wrapping_add(i64::from(pos.y)))
            .wrapping_mul(31)
            .wrapping_add(i64::from(pos.z));
        self.hash = (self.hash ^ (mixed as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(state))
            .wrapping_mul(WRITE_HASH_PRIME);
        if let Some(e) = &mut self.events {
            e.push(WriteEvent {
                pos,
                state,
                flags,
                at_draw,
            });
        }
    }
}

/// One 16x16x16 section: uniform until the first write that differs, dense (4096 states) otherwise.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sec {
    pub uniform: StateId,
    /// Index of the 4096-entry slot in `Core::store`, or [`NO_DENSE`].
    pub dense: u32,
    /// Number of non-air voxels (`nonEmptyBlockCount`).
    pub non_empty: u16,
    pub dirty: bool,
    pub orig_uniform: StateId,
    pub orig_dense: u32,
}

/// De-duplication key of a scheduled tick: `(kind, registry id, x, y, z)`.
pub(super) type TickKey = (u8, u32, i32, i32, i32);

/// Everything that changes while a job runs, and the buffers that are reused from job to job.
#[derive(Clone, Debug, Default)]
pub(super) struct Core {
    pub secs: Vec<Sec>,
    pub store: Vec<StateId>,
    /// Section indices in the order they were first written.
    pub dirty: Vec<u32>,
    /// `chunk * 6 + kind`: the first-available y of each of the 256 columns, `None` = no such map.
    pub maps: Vec<Option<Vec<i32>>>,
    /// The map as it was before its first change of this job (valid when `map_touched`).
    pub map_orig: Vec<Option<Vec<i32>>>,
    pub map_touched: Vec<bool>,
    pub be_ops: Vec<Vec<BeOp>>,
    pub post_marks: Vec<Vec<BlockPos>>,
    pub new_block_ticks: Vec<Vec<Tick>>,
    pub new_fluid_ticks: Vec<Vec<Tick>>,
    /// Existing ticks of the frame as `(kind, id, x, y, z)`: the de-duplication keys.
    pub existing: Vec<TickKey>,
    existing_set: Option<HashSet<TickKey>>,
    pub poi: Vec<PoiEvent>,
    pub light_writes: Vec<(BlockPos, StateId, bool)>,
    pub brightness_reads: Vec<(BlockPos, bool)>,
    pub wtrace: Option<WriteTrace>,
    /// Draws of the current feature segment, set by the feature code before it writes (trace ordering only).
    pub clock: u64,
    /// `WorldGenRegion.getRandom()`: created on first use, shared by every feature of the job (see
    /// [`SnapshotWorld::with_region_random`]).
    pub region_random: Option<crate::features::random::XoroshiroRandomSource>,
}

/// A nine-chunk window (chunk columns `cx-1..=cx+1`, `cz-1..=cz+1`).
#[derive(Clone, Debug)]
pub struct SnapshotWorld {
    min_y: i32,
    height: i32,
    sea_level: i32,
    nsec: usize,
    cx: i32,
    cz: i32,
    air: StateId,
    void_air: StateId,
    seed: i64,
    biome_zoom_seed: i64,
    tables: Arc<WorldTables>,
    /// Persisted chunk status index per chunk (z-major).
    status: [u8; 9],
    light_replay: bool,
    light_replay_init_flag: bool,
    light_replay_mask: u16,
    suffix_from: usize,
    /// `((qy * 12 + qz) * 12 + qx)` over the 12 x 12 quart window.
    biomes: Vec<u16>,
    core: RefCell<Core>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

fn snap(msg: &str) -> ExecError {
    ExecError::Snapshot(msg.to_owned())
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        let end = self.offset.checked_add(n).ok_or_else(|| snap("length overflow"))?;
        let b = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| snap("truncated frame"))?;
        self.offset = end;
        Ok(b)
    }
    fn byte(&mut self) -> Res<u8> {
        let b = *self.bytes.get(self.offset).ok_or_else(|| snap("truncated frame"))?;
        self.offset += 1;
        Ok(b)
    }
    fn int(&mut self) -> Res<i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn long(&mut self) -> Res<i64> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    /// LEB128 `u32`.
    fn count(&mut self) -> Res<usize> {
        let mut n = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.byte()?;
            if shift == 28 && b & 0xf0 != 0 {
                return Err(snap("varint overflow"));
            }
            n |= u32::from(b & 127) << shift;
            if b & 128 == 0 {
                return Ok(n as usize);
            }
        }
        Err(snap("varint overflow"))
    }
    /// A v2 box in inclusive minX, minY, minZ, maxX, maxY, maxZ order.
    fn structure_box(&mut self) -> Res<[i32; 6]> {
        let mut bounds = [0; 6];
        for coordinate in &mut bounds {
            *coordinate = self.int()?;
        }
        let [min_x, min_y, min_z, max_x, max_y, max_z] = bounds;
        if min_x > max_x || min_y > max_y || min_z > max_z {
            return Err(snap("structure box shape"));
        }
        for corner in [BlockPos::new(min_x, min_y, min_z), BlockPos::new(max_x, max_y, max_z)] {
            if BlockPos::of(corner.as_long()) != corner {
                return Err(snap("structure box coordinate"));
            }
        }
        Ok(bounds)
    }

    fn structure_reference_index(&mut self, cx: i32, cz: i32) -> Res<usize> {
        let owner_x = self.int()?;
        let owner_z = self.int()?;
        if owner_x.abs_diff(cx).max(owner_z.abs_diff(cz)) > STRUCTURE_REFERENCE_RADIUS as u32 {
            return Err(snap("ancient city start coordinate"));
        }
        let column = (owner_x - cx + STRUCTURE_REFERENCE_RADIUS) as usize;
        let row = (owner_z - cz + STRUCTURE_REFERENCE_RADIUS) as usize;
        Ok(row * STRUCTURE_REFERENCE_DIAMETER + column)
    }

    /// Validate the claimed placements against the independent center-reference records. Java already
    /// applied steps 0 through 7. The kernel keeps only the suffix cutoff.
    fn ancient_city_suffix(&mut self, cx: i32, cz: i32, min_y: i32, height: i32, flags: u8) -> Res<usize> {
        if flags & FLAG_GENERATE_STRUCTURES == 0 || (min_y, height) != (-64, 384) {
            return Err(snap("ancient city snapshot domain"));
        }
        let area = self.structure_box()?;
        let (x, z) = (cx * 16, cz * 16); // The header already checked the entire 3x3 chunk range.
        if area != [x, min_y + 1, z, x + 15, min_y + height - 1, z + 15] {
            return Err(snap("ancient city writable box"));
        }
        let suffix_from = usize::from(self.byte()?);
        if suffix_from != ANCIENT_CITY_SUFFIX_FROM {
            return Err(snap("ancient city suffix cutoff"));
        }
        let start_count = self.count()?;
        if !(1..=MAX_STRUCTURE_STARTS).contains(&start_count) {
            return Err(snap("ancient city start count"));
        }
        let mut claims = [None; MAX_STRUCTURE_STARTS];
        let mut intersects = false;
        for _ in 0..start_count {
            let begin = self.offset;
            let index = self.structure_reference_index(cx, cz)?;
            if claims[index].is_some() {
                return Err(snap("duplicate ancient city start"));
            }
            const CITY_ID: &[u8] = b"minecraft:ancient_city";
            if self.take(CITY_ID.len())? != CITY_ID {
                return Err(snap("ancient city structure id"));
            }
            let start = self.structure_box()?;
            let piece_count = self.count()?;
            if !(1..=MAX_STRUCTURE_PIECES).contains(&piece_count) {
                return Err(snap("ancient city piece count"));
            }
            for _ in 0..piece_count {
                let piece = self.structure_box()?;
                if !(0..3).all(|axis| start[axis] <= piece[axis] && piece[axis + 3] <= start[axis + 3]) {
                    return Err(snap("ancient city piece outside start"));
                }
                // BoundingBox.intersects uses closed intervals on all three axes.
                intersects |= (0..3).all(|axis| piece[axis] <= area[axis + 3] && area[axis] <= piece[axis + 3]);
            }
            claims[index] = Some(&self.bytes[begin..self.offset]);
        }
        if !intersects {
            return Err(snap("ancient city has no intersecting piece"));
        }
        if self.take(4)? != b"SRB1" || self.count()? != start_count {
            return Err(snap("structure binding header or reference count"));
        }
        // A unique match for each witness and equal cardinality imply exact set equality. Compare complete
        // records under the owner key, not just the owner sets or a recomputable frame digest.
        for _ in 0..start_count {
            let begin = self.offset;
            let index = self.structure_reference_index(cx, cz)?;
            let claim = claims[index]
                .take()
                .ok_or_else(|| snap("missing or repeated structure binding owner"))?;
            self.offset = begin;
            if self.take(claim.len())? != claim {
                return Err(snap("structure binding differs from claimed start"));
            }
        }
        Ok(suffix_from)
    }

    /// A raw `long[]` as its bytes (`count` then `8 * count` bytes), without copying.
    fn words(&mut self, max: usize) -> Res<&'a [u8]> {
        let n = self.count()?;
        if n > max {
            return Err(snap("word count"));
        }
        self.take(n * 8)
    }

    /// Header of one palette container: the palette of global ids (into `palette`), the storage width, and the packed
    /// words (`None` for a single-value container). Width and palette size must agree like vanilla's.
    fn container_head(&mut self, size: usize, palette: &mut Vec<u32>) -> Res<(usize, Option<&'a [u8]>)> {
        let n = self.count()?;
        if n == 0 || n > size {
            return Err(snap("palette size"));
        }
        palette.clear();
        for _ in 0..n {
            palette.push(u32::try_from(self.count()?).map_err(|_| snap("palette id"))?);
        }
        let bits = usize::from(self.byte()?);
        if bits > 32 || (bits == 0) != (n == 1) || (bits != 0 && (1u64 << bits) < n as u64) {
            return Err(snap("palette bits"));
        }
        if bits == 0 {
            return Ok((0, None));
        }
        let words = self.words(size)?;
        let per = 64 / bits;
        if words.len() / 8 != size.div_ceil(per) {
            return Err(snap("storage length"));
        }
        Ok((bits, Some(words)))
    }
}

/// Unpacks `out.len()` bit-packed indices (no entry straddles a word) through `pal`; `None` when an index is outside the
/// palette. Returns the number of entries whose palette slot is flagged in `weight` (the non-air count).
fn unpack_through(words: &[u8], bits: usize, pal: &[StateId], weight: &[bool], out: &mut [StateId]) -> Option<usize> {
    let per = 64 / bits;
    let mask = (1u64 << bits) - 1;
    let mut i = 0;
    let mut heavy = 0usize;
    for w in words.as_chunks::<8>().0 {
        let mut v = u64::from_le_bytes(*w);
        let end = (i + per).min(out.len());
        while i < end {
            let idx = (v & mask) as usize;
            v >>= bits;
            let state = *pal.get(idx)?;
            out[i] = state;
            heavy += usize::from(weight[idx]);
            i += 1;
        }
    }
    Some(heavy)
}

impl SnapshotWorld {
    /// A world filled with one state (tests and synthetic fixtures); biome id and heightmaps are set afterwards.
    pub fn filled(
        env: &ExecEnv,
        (cx, cz): (i32, i32),
        (min_y, height, sea_level): (i32, i32, i32),
        fill: StateId,
        biome: u16,
        biome_zoom_seed: i64,
    ) -> Res<Self> {
        if height <= 0 || height % 16 != 0 || min_y % 16 != 0 || height > 1024 {
            return Err(ExecError::Config("world height".into()));
        }
        cx.checked_mul(16)
            .and_then(|x| x.checked_sub(16))
            .and_then(|x| x.checked_add(48))
            .ok_or_else(|| snap("chunk x"))?;
        cz.checked_mul(16)
            .and_then(|z| z.checked_sub(16))
            .and_then(|z| z.checked_add(48))
            .ok_or_else(|| snap("chunk z"))?;
        env.state(fill)?;
        min_y.checked_add(height).ok_or_else(|| snap("y range"))?;
        let mut world = Self {
            min_y,
            height,
            sea_level,
            nsec: (height / 16) as usize,
            cx,
            cz,
            air: env.air,
            void_air: env.void_air,
            seed: 0,
            biome_zoom_seed,
            tables: Arc::clone(&env.tables),
            status: [FIRST_FINAL_STATUS + 1; 9],
            light_replay: false,
            light_replay_init_flag: false,
            light_replay_mask: 0,
            suffix_from: KERNEL_FROM_STEP,
            biomes: vec![biome; (144 * (height / 4)) as usize],
            core: RefCell::new(Core::default()),
        };
        world.reset_core(Some(fill));
        Ok(world)
    }

    /// Clears the mutable state and rebuilds the section table (`fill` = all uniform; `None` = left to the decoder).
    fn reset_core(&mut self, fill: Option<StateId>) {
        let nsec = self.nsec;
        let tables = Arc::clone(&self.tables);
        let core = self.core.get_mut();
        core.secs.clear();
        core.store.clear();
        core.dirty.clear();
        core.maps.clear();
        core.maps.resize(9 * HM_COUNT, None);
        core.map_orig.clear();
        core.map_orig.resize(9 * HM_COUNT, None);
        core.map_touched.clear();
        core.map_touched.resize(9 * HM_COUNT, false);
        core.be_ops.iter_mut().for_each(Vec::clear);
        core.post_marks.iter_mut().for_each(Vec::clear);
        core.be_ops.resize(9, Vec::new());
        core.post_marks.resize(9, Vec::new());
        for v in core.new_block_ticks.iter_mut().chain(core.new_fluid_ticks.iter_mut()) {
            v.clear();
        }
        core.new_block_ticks.resize(9, Vec::new());
        core.new_fluid_ticks.resize(9, Vec::new());
        core.existing.clear();
        core.existing_set = None;
        core.poi.clear();
        core.wtrace = None;
        core.clock = 0;
        core.region_random = None;
        if let Some(fill) = fill {
            let non_empty = if tables.is_air(fill) { 0 } else { SECTION as u16 };
            core.secs.resize(
                9 * nsec,
                Sec {
                    uniform: fill,
                    dense: NO_DENSE,
                    non_empty,
                    dirty: false,
                    orig_uniform: fill,
                    orig_dense: NO_DENSE,
                },
            );
        }
    }

    pub fn chunk(&self) -> (i32, i32) {
        (self.cx, self.cz)
    }

    /// The first decoration step for Rust after the Java prefix (6 in FSN1 v1, 8 in FSN1 v2).
    pub fn suffix_from(&self) -> usize {
        self.suffix_from
    }

    /// The world seed of the frame (`level.getSeed()`).
    pub fn seed(&self) -> i64 {
        self.seed
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.seed = seed;
    }

    /// Persisted status index of one of the nine chunks (z-major).
    pub fn chunk_status(&self, chunk: usize) -> Option<u8> {
        self.status.get(chunk).copied()
    }

    pub fn sections(&self) -> usize {
        self.nsec
    }

    /// Number of block states of the image this world was decoded against.
    pub fn state_count(&self) -> usize {
        self.tables.flags.len()
    }

    /// Number of sections of the window that hold at least one non-air voxel.
    pub fn non_empty_sections(&self) -> usize {
        self.core.borrow().secs.iter().filter(|s| s.non_empty != 0).count()
    }

    pub(super) fn core(&self) -> Ref<'_, Core> {
        self.core.borrow()
    }

    pub(super) fn air(&self) -> StateId {
        self.air
    }

    pub(super) fn is_air(&self, id: StateId) -> bool {
        self.tables.is_air(id)
    }

    /// The distinct global biome ids stored in the nine chunks' quart containers, ascending.
    pub fn distinct_biomes(&self) -> Vec<u32> {
        let mut seen: std::collections::BTreeSet<u16> = std::collections::BTreeSet::new();
        seen.extend(self.biomes.iter().copied());
        seen.into_iter().map(u32::from).collect()
    }

    fn x0(&self) -> i32 {
        self.cx * 16 - 16
    }
    fn z0(&self) -> i32 {
        self.cz * 16 - 16
    }

    /// `(chunk index, local x, local z)` of a column inside the window.
    #[inline]
    fn column(&self, x: i32, z: i32) -> Res<(usize, usize, usize)> {
        let dx = i64::from(x) - i64::from(self.x0());
        let dz = i64::from(z) - i64::from(self.z0());
        if !(0..i64::from(WINDOW)).contains(&dx) || !(0..i64::from(WINDOW)).contains(&dz) {
            return Err(ExecError::Outside(BlockPos::new(x, self.min_y, z)));
        }
        Ok((
            ((dz >> 4) * 3 + (dx >> 4)) as usize,
            (dx & 15) as usize,
            (dz & 15) as usize,
        ))
    }

    #[inline]
    fn in_build_height(&self, y: i32) -> bool {
        i64::from(y) >= i64::from(self.min_y) && i64::from(y) < i64::from(self.min_y) + i64::from(self.height)
    }

    /// `(section table index, voxel index in the section)` for a position inside the window and the build height.
    #[inline]
    fn locate(&self, chunk: usize, lx: usize, y: i32, lz: usize) -> (usize, usize) {
        let dy = (i64::from(y) - i64::from(self.min_y)) as usize;
        (chunk * self.nsec + (dy >> 4), ((dy & 15) << 8) | (lz << 4) | lx)
    }

    #[inline]
    fn raw(core: &Core, sec: usize, local: usize) -> StateId {
        let s = &core.secs[sec];
        if s.dense == NO_DENSE {
            s.uniform
        } else {
            core.store[s.dense as usize * SECTION + local]
        }
    }

    /// `ProtoChunk.getBlockState` of a position inside the window and the build height.
    #[inline]
    fn proto_state(&self, core: &Core, chunk: usize, lx: usize, y: i32, lz: usize) -> StateId {
        let (sec, local) = self.locate(chunk, lx, y, lz);
        if core.secs[sec].non_empty == 0 {
            self.air
        } else {
            Self::raw(core, sec, local)
        }
    }

    /// Writes one voxel (test/fixture helper; keeps the section counts, records nothing).
    pub fn set_state(&mut self, pos: BlockPos, id: StateId) -> Res<()> {
        let (chunk, lx, lz) = self.column(pos.x, pos.z)?;
        if !self.in_build_height(pos.y) {
            return Err(ExecError::Outside(pos));
        }
        if usize::from(id) >= self.tables.flags.len() {
            return Err(ExecError::Snapshot(format!("unknown block state id {id}")));
        }
        let (sec, local) = self.locate(chunk, lx, pos.y, lz);
        let tables = Arc::clone(&self.tables);
        let core = self.core.get_mut();
        let old = Self::raw(core, sec, local);
        Self::store_voxel(core, &tables, sec, local, id);
        let _ = old;
        Ok(())
    }

    /// Stores one voxel and maintains `non_empty`; materialises a uniform section on the first differing write.
    fn store_voxel(core: &mut Core, tables: &WorldTables, sec: usize, local: usize, id: StateId) -> StateId {
        let s = core.secs[sec];
        if s.dense == NO_DENSE {
            if s.uniform == id {
                return id;
            }
            let slot = (core.store.len() / SECTION) as u32;
            let start = core.store.len();
            core.store.resize(start + SECTION, s.uniform);
            core.secs[sec].dense = slot;
        }
        let at = core.secs[sec].dense as usize * SECTION + local;
        let old = core.store[at];
        core.store[at] = id;
        let (was, is) = (!tables.is_air(old), !tables.is_air(id));
        let s = &mut core.secs[sec];
        if was && !is {
            s.non_empty -= 1;
        } else if !was && is {
            s.non_empty += 1;
        }
        old
    }

    /// Marks a section written and saves its content as of the frame the first time.
    fn touch_section(core: &mut Core, sec: usize) {
        if core.secs[sec].dirty {
            return;
        }
        let s = core.secs[sec];
        let (orig_uniform, orig_dense) = if s.dense == NO_DENSE {
            (s.uniform, NO_DENSE)
        } else {
            let slot = (core.store.len() / SECTION) as u32;
            let from = s.dense as usize * SECTION;
            core.store.extend_from_within(from..from + SECTION);
            (s.uniform, slot)
        };
        let s = &mut core.secs[sec];
        s.dirty = true;
        s.orig_uniform = orig_uniform;
        s.orig_dense = orig_dense;
        core.dirty.push(sec as u32);
    }

    /// Stores a heightmap for one of the nine chunks (`chunk` z-major index), first-available y per `z * 16 + x`.
    pub fn set_heightmap(&mut self, chunk: usize, kind: u8, values: Vec<i32>) -> Res<()> {
        if chunk >= 9 || usize::from(kind) >= HM_COUNT || values.len() != 256 {
            return Err(ExecError::Config("heightmap slot".into()));
        }
        self.core.get_mut().maps[chunk * HM_COUNT + usize::from(kind)] = Some(values);
        Ok(())
    }

    /// Test helper: the persisted status index of one chunk (z-major).
    #[cfg(test)]
    pub fn set_chunk_status(&mut self, chunk: usize, status: u8) {
        self.status[chunk] = status;
    }

    /// Test helper: drops a stored heightmap so that the next read primes it.
    #[cfg(test)]
    pub fn clear_heightmap(&mut self, chunk: usize, kind: u8) {
        self.core.get_mut().maps[chunk * HM_COUNT + usize::from(kind)] = None;
    }

    /// Test helper: a scheduled tick of the frame (de-duplication key).
    #[cfg(test)]
    pub fn add_existing_tick(&mut self, kind: TickKind, id: u32, pos: BlockPos) {
        let tag = u8::from(kind == TickKind::Fluid);
        let core = self.core.get_mut();
        core.existing.push((tag, id, pos.x, pos.y, pos.z));
        core.existing_set = None;
    }

    /// Whether a stored (not primed) heightmap exists.
    pub fn has_stored_heightmap(&self, chunk: usize, kind: u8) -> bool {
        self.core
            .borrow()
            .maps
            .get(chunk * HM_COUNT + usize::from(kind))
            .is_some_and(Option::is_some)
    }

    /// Sets one quart biome (global id) for tests.
    pub fn set_quart_biome(&mut self, qx: i32, qy: i32, qz: i32, biome: u16) -> Res<()> {
        let i = self.quart_index(qx, qy, qz, false)?;
        self.biomes[i] = biome;
        Ok(())
    }

    fn quart_index(&self, qx: i32, qy: i32, qz: i32, clamp_y: bool) -> Res<usize> {
        let (qx0, qz0) = (self.x0() >> 2, self.z0() >> 2);
        let (ix, iz) = (i64::from(qx) - i64::from(qx0), i64::from(qz) - i64::from(qz0));
        if !(0..12).contains(&ix) || !(0..12).contains(&iz) {
            return Err(ExecError::Outside(BlockPos::new(
                qx.wrapping_mul(4),
                self.min_y,
                qz.wrapping_mul(4),
            )));
        }
        let min_q = self.min_y >> 2;
        let max_q = min_q + (self.height >> 2) - 1;
        let qy = if clamp_y { qy.clamp(min_q, max_q) } else { qy };
        if qy < min_q || qy > max_q {
            return Err(ExecError::Outside(BlockPos::new(
                qx.wrapping_mul(4),
                qy.wrapping_mul(4),
                qz.wrapping_mul(4),
            )));
        }
        Ok(((qy - min_q) as usize * 12 + iz as usize) * 12 + ix as usize)
    }

    /// What `Heightmap.primeHeightmaps` computes for one column of one type: the first available y, scanning down
    /// from the top and skipping plain air; the minimum when no block counts.
    pub fn recompute_heightmap(&self, kind: u8, x: i32, z: i32) -> Res<i32> {
        let (chunk, lx, lz) = self.column(x, z)?;
        let core = self.core.borrow();
        self.prime_column(&core, kind, chunk, lx, lz)
    }

    fn prime_column(&self, core: &Core, kind: u8, chunk: usize, lx: usize, lz: usize) -> Res<i32> {
        let masks = self
            .tables
            .hm_masks
            .as_ref()
            .ok_or_else(|| ExecError::Registry("heightmap predicate tags are not baked".into()))?;
        for y in (self.min_y..self.min_y + self.height).rev() {
            let id = self.proto_state(core, chunk, lx, y, lz);
            if id == self.air {
                continue;
            }
            let mask = masks
                .get(usize::from(id))
                .ok_or_else(|| ExecError::Snapshot("unknown block state id".into()))?;
            if mask & (1 << kind) != 0 {
                return Ok(y + 1);
            }
        }
        Ok(self.min_y)
    }

    fn prime_map(&self, core: &Core, kind: u8, chunk: usize) -> Res<Vec<i32>> {
        let mut out = Vec::with_capacity(256);
        for lz in 0..16 {
            for lx in 0..16 {
                out.push(self.prime_column(core, kind, chunk, lx, lz)?);
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------------------------------------------ writes

    /// `WorldGenRegion.ensureCanWrite` for the FEATURES step: the position's chunk lies in the 3x3 write zone.
    pub fn can_write(&self, pos: BlockPos) -> bool {
        self.column(pos.x, pos.z).is_ok()
    }

    /// `WorldGenRegion.getRandom()`: `RandomState.getOrCreateRandomFactory("minecraft:worldgen_region_random")` at the
    /// world position of the centre chunk, a xoroshiro source created on first use and shared by all features of the
    /// job (its state is not part of any feature's own draw sequence).
    pub fn with_region_random<T>(&self, f: impl FnOnce(&mut crate::features::random::XoroshiroRandomSource) -> T) -> T {
        use gaius_noise::random::{RandomKind, RandomSource};
        let mut core = self.core.borrow_mut();
        let random = core.region_random.get_or_insert_with(|| {
            let mut base = RandomSource::new(RandomKind::Xoroshiro, self.seed);
            let factory = base
                .fork_positional()
                .from_hash_of("minecraft:worldgen_region_random")
                .fork_positional();
            let at = factory.at(self.cx.wrapping_mul(16), 0, self.cz.wrapping_mul(16));
            match at {
                RandomSource::Xoroshiro(x) => crate::features::random::XoroshiroRandomSource::from_source(x),
                RandomSource::Legacy(_) => crate::features::random::XoroshiroRandomSource::new(0),
            }
        });
        f(random)
    }

    /// Starts counting writes for a new feature segment (`FeaturesTrace263.begin`); `events` keeps every single write.
    pub fn begin_write_trace(&self, events: bool) {
        self.core.borrow_mut().wtrace = Some(WriteTrace::new(events));
    }

    /// Tells the world how many draws the current feature segment has made, so that a recorded write lands between the
    /// right draws of the trace.
    pub fn set_clock(&self, draws: u64) {
        self.core.borrow_mut().clock = draws;
    }

    /// The writes counted since [`Self::begin_write_trace`] (the counters restart empty).
    pub fn take_write_trace(&self) -> Option<WriteTrace> {
        self.core.borrow_mut().wtrace.take()
    }

    /// `BulkSectionAccess.getBlockState(pos)`: the raw voxel of the section, plain air above or below the sections;
    /// a column outside the window is an error (the region throws when the section is fetched).
    pub fn section_state(&self, pos: BlockPos) -> Res<StateId> {
        if !self.in_build_height(pos.y) {
            return Ok(self.air);
        }
        let (chunk, lx, lz) = self.column(pos.x, pos.z)?;
        let (sec, local) = self.locate(chunk, lx, pos.y, lz);
        let core = self.core.borrow();
        if mutant("section-read-uses-region-semantic") {
            return Ok(self.proto_state(&core, chunk, lx, pos.y, lz));
        }
        Ok(Self::raw(&core, sec, local))
    }

    /// `LevelChunkSection.setBlockState(x, y, z, state, false)` as `OreFeature` calls it through `BulkSectionAccess`:
    /// the voxel changes, nothing else does (no heightmap, no block entity, no mark). The position must be inside the
    /// build height and `can_write`; returns the previous state.
    pub fn section_set_state(&self, pos: BlockPos, state: StateId) -> Res<StateId> {
        if usize::from(state) >= self.tables.flags.len() {
            return Err(ExecError::Snapshot(format!("unknown block state id {state}")));
        }
        if !self.in_build_height(pos.y) {
            return Err(ExecError::Outside(pos));
        }
        let (chunk, lx, lz) = self.column(pos.x, pos.z)?;
        let (sec, local) = self.locate(chunk, lx, pos.y, lz);
        let mut core = self.core.borrow_mut();
        let clock = core.clock;
        Self::touch_section(&mut core, sec);
        let old = Self::store_voxel(&mut core, &self.tables, sec, local, state);
        if (self.light_replay_mask & (1u16 << chunk)) != 0 {
            core.light_writes.push((pos, state, false));
        }
        if let Some(t) = &mut core.wtrace {
            t.record(pos, state, 0, clock);
        }
        if mutant("section-write-updates-heightmaps") {
            self.update_heightmaps(&mut core, chunk, lx, pos.y, lz, state)?;
        }
        Ok(old)
    }

    /// `WorldGenRegion.setBlock(pos, state, flags)` (the recursion depth is irrelevant): `false` when the position is
    /// outside the write zone; otherwise `ProtoChunk.setBlockState` with its heightmap updates, then the point-of-interest
    /// log, the block entity marker and the post-processing mark. Anything the kernel does not model (a position outside
    /// the build height, a point-of-interest block on either side) is an error that declines the chunk.
    pub fn region_set_block(&self, pos: BlockPos, state: StateId, flags: i32) -> Res<bool> {
        let tables = &self.tables;
        let new_flags = *tables
            .flags
            .get(usize::from(state))
            .ok_or_else(|| ExecError::Snapshot(format!("unknown block state id {state}")))?;
        let Ok((chunk, lx, lz)) = self.column(pos.x, pos.z) else {
            return Ok(false);
        };
        if !self.in_build_height(pos.y) {
            return Err(ExecError::Unsupported("region write outside the build height".into()));
        }
        let (sec, local) = self.locate(chunk, lx, pos.y, lz);
        let mut core = self.core.borrow_mut();
        let core = &mut *core;
        if (self.light_replay_mask & (1u16 << chunk)) != 0 {
            core.light_writes.push((pos, state, true));
        }
        let clock = core.clock;
        // ProtoChunk.setBlockState: a section with only air stays untouched when plain air is written into it
        let old = if core.secs[sec].non_empty == 0 && state == self.air && !mutant("region-air-shortcut-dropped") {
            state
        } else {
            let old = Self::raw(core, sec, local);
            let old_flags = tables.flags.get(usize::from(old)).copied().unwrap_or(0);
            let poi_bits = if mutant("audit-poi-old-flags-ignored") {
                new_flags
            } else {
                old_flags | new_flags
            };
            if poi_bits & flag::POI_BLOCK != 0 && poi_bits & flag::POI_ALWAYS == 0 && !mutant("poi-block-write-allowed")
            {
                return Err(ExecError::Unsupported(
                    "write involving a point of interest block".into(),
                ));
            }
            Self::touch_section(core, sec);
            Self::store_voxel(core, tables, sec, local, state);
            if let Some(t) = &mut core.wtrace {
                t.record(pos, state, 0, clock);
            }
            self.update_heightmaps(core, chunk, lx, pos.y, lz, state)?;
            if poi_bits & flag::POI_ALWAYS != 0 {
                // RecordingRegion.setBlock: `hasPoi(old) || hasPoi(state)` is true whenever one side is an always-POI block
                core.poi.push(PoiEvent { pos, old, new: state });
            }
            old
        };
        if let Some(t) = &mut core.wtrace {
            t.record(pos, state, flags | 0x1000, clock);
        }
        // the point-of-interest call log only records calls that involve a point of interest block (none can reach here)
        let old_flags = tables.flags.get(usize::from(old)).copied().unwrap_or(0);
        if new_flags & flag::BLOCK_ENTITY != 0 {
            core.be_ops[chunk].push(BeOp::SetDummy(pos));
        } else if old_flags & flag::BLOCK_ENTITY != 0 {
            core.be_ops[chunk].push(BeOp::Remove(pos));
        }
        if flags & 16 == 0 || mutant("post-process-ignores-flag16") {
            let post = if new_flags & flag::POST_SELF != 0 {
                Some(pos)
            } else if new_flags & flag::POST_ABOVE != 0 {
                Some(pos.above())
            } else {
                None
            };
            if let Some(p) = post {
                let (pc, _, _) = self.column(p.x, p.z)?;
                core.post_marks[pc].push(p);
            }
        }
        Ok(true)
    }

    /// `WorldGenRegion.getBlockEntity(pos)` on a bee nest followed by `BeehiveBlockEntity.storeBee` for each of `ticks`:
    /// the block entity object replaces the dummy marker (op log entry `setBlockEntity`).
    pub fn beehive_entity(&self, pos: BlockPos, ticks: &[i32]) -> Res<()> {
        if ticks.len() > 3 {
            return Err(ExecError::Unsupported("more than three bees in a hive".into()));
        }
        let (chunk, _, _) = self.column(pos.x, pos.z)?;
        let mut arr = [0i32; 3];
        arr[..ticks.len()].copy_from_slice(ticks);
        self.core.borrow_mut().be_ops[chunk].push(BeOp::Beehive {
            pos,
            n: ticks.len() as u8,
            ticks: arr,
        });
        Ok(())
    }

    /// `ChunkAccess.markPosForPostProcessing(pos)` on the chunk of `pos` (the handoff logs every call in order; the
    /// real chunk ignores positions outside its build height when the log is installed).
    pub fn mark_post_process(&self, pos: BlockPos) -> Res<()> {
        let (chunk, _, _) = self.column(pos.x, pos.z)?;
        self.core.borrow_mut().post_marks[chunk].push(pos);
        Ok(())
    }

    /// The heightmap part of `ProtoChunk.setBlockState`: every map the persisted status finishes is updated in place,
    /// a missing one is primed afterwards.
    fn update_heightmaps(
        &self,
        core: &mut Core,
        chunk: usize,
        lx: usize,
        y: i32,
        lz: usize,
        state: StateId,
    ) -> Res<()> {
        let status = self.status[chunk];
        let masks = self.tables.hm_masks.as_ref();
        let mut missing: [bool; HM_COUNT] = [false; HM_COUNT];
        for kind in 0..HM_COUNT as u8 {
            let in_set = if mutant("heightmap-update-wg-too") {
                true
            } else if status >= FIRST_FINAL_STATUS || mutant("heightmap-final-set-always") {
                kind != super::HM_WORLD_SURFACE_WG && kind != super::HM_OCEAN_FLOOR_WG
            } else {
                kind == super::HM_WORLD_SURFACE_WG || kind == super::HM_OCEAN_FLOOR_WG
            };
            if !in_set {
                continue;
            }
            let slot = chunk * HM_COUNT + usize::from(kind);
            if core.maps[slot].is_none() {
                missing[usize::from(kind)] = true;
                continue;
            }
            let masks = masks.ok_or_else(|| ExecError::Registry("heightmap predicate tags are not baked".into()))?;
            let opaque = |s: StateId| masks.get(usize::from(s)).is_some_and(|m| m & (1 << kind) != 0);
            let idx = lz * 16 + lx;
            let first = core.maps[slot].as_ref().map_or(self.min_y, |m| m[idx]);
            let mut new_value = None;
            if i64::from(y) <= i64::from(first) - 2 {
                // far below the surface: nothing to do
            } else if opaque(state) {
                if y >= first {
                    new_value = Some(y + 1);
                }
            } else if first - 1 == y && !mutant("heightmap-no-scan") {
                let mut found = self.min_y;
                let mut yy = y - 1;
                while yy >= self.min_y {
                    if opaque(self.proto_state(core, chunk, lx, yy, lz)) {
                        found = yy + 1;
                        break;
                    }
                    yy -= 1;
                }
                new_value = Some(found);
            }
            if let Some(v) = new_value {
                if !core.map_touched[slot] {
                    core.map_orig[slot] = core.maps[slot].clone();
                    core.map_touched[slot] = true;
                }
                if let Some(m) = core.maps[slot].as_mut() {
                    m[idx] = v;
                }
            }
        }
        for kind in 0..HM_COUNT as u8 {
            if missing[usize::from(kind)] && !mutant("heightmap-missing-not-primed") {
                let slot = chunk * HM_COUNT + usize::from(kind);
                let map = self.prime_map(core, kind, chunk)?;
                core.map_touched[slot] = true;
                core.map_orig[slot] = None;
                core.maps[slot] = Some(map);
            }
        }
        Ok(())
    }

    /// `LevelAccessor.scheduleTick` into the proto chunk of `pos` (priority normal, delay dropped): a tick that is
    /// already scheduled for the same type and position is ignored (`ProtoChunkTicks.schedule`).
    pub fn schedule_tick(&self, kind: TickKind, id: u32, pos: BlockPos) -> Res<()> {
        let (chunk, _, _) = self.column(pos.x, pos.z)?;
        let mut core = self.core.borrow_mut();
        let core = &mut *core;
        if core.existing_set.is_none() {
            core.existing_set = Some(core.existing.iter().copied().collect());
        }
        let tag = match kind {
            TickKind::Block => 0u8,
            TickKind::Fluid => 1u8,
        };
        let fresh = core
            .existing_set
            .as_mut()
            .is_some_and(|s| s.insert((tag, id, pos.x, pos.y, pos.z)) || mutant("tick-dedupe-off"));
        if fresh {
            let tick = Tick {
                id,
                pos,
                priority: PRIORITY_NORMAL,
            };
            match kind {
                TickKind::Block => core.new_block_ticks[chunk].push(tick),
                TickKind::Fluid => core.new_fluid_ticks[chunk].push(tick),
            }
        }
        Ok(())
    }
}

impl WorldView for SnapshotWorld {
    fn min_y(&self) -> i32 {
        self.min_y
    }
    fn height(&self) -> i32 {
        self.height
    }
    fn sea_level(&self) -> i32 {
        self.sea_level
    }

    #[inline]
    fn state_id(&self, pos: BlockPos) -> Res<StateId> {
        let (chunk, lx, lz) = self.column(pos.x, pos.z)?;
        if !self.in_build_height(pos.y) {
            return Ok(self.void_air);
        }
        let core = self.core.borrow();
        Ok(self.proto_state(&core, chunk, lx, pos.y, lz))
    }

    fn heightmap(&self, kind: u8, x: i32, z: i32) -> Res<i32> {
        if usize::from(kind) >= HM_COUNT {
            return Err(ExecError::Config(format!("heightmap type {kind}")));
        }
        let (chunk, lx, lz) = self.column(x, z)?;
        let slot = chunk * HM_COUNT + usize::from(kind);
        {
            let core = self.core.borrow();
            if let Some(map) = &core.maps[slot] {
                return Ok(map[lz * 16 + lx]);
            }
        }
        let primed = {
            let core = self.core.borrow();
            self.prime_map(&core, kind, chunk)?
        };
        let mut core = self.core.borrow_mut();
        let value = primed[lz * 16 + lx];
        if core.maps[slot].is_none() {
            core.map_touched[slot] = true;
            core.map_orig[slot] = None;
            core.maps[slot] = Some(primed);
        }
        Ok(value)
    }

    fn biome(&self, pos: BlockPos) -> Res<u32> {
        self.column(pos.x, pos.z)?;
        if pos.y.unsigned_abs() > (1 << 28) {
            return Err(ExecError::Unsupported("biome lookup at an extreme y".into()));
        }
        let [qx, qy, qz] = crate::biome::zoom(self.biome_zoom_seed, pos.x, pos.y, pos.z);
        Ok(u32::from(self.biomes[self.quart_index(qx, qy, qz, true)?]))
    }
}

impl SnapshotWorld {
    /// Decodes a complete `FSN1` frame, binding global state and biome ids to the image's tables. Every malformed or
    /// inconsistent input is an error; nothing panics.
    pub fn decode(bytes: &[u8], env: &ExecEnv) -> Res<Self> {
        let mut world = Self::filled(env, (0, 0), (-64, 384, 63), env.air, 0, 0)?;
        world.decode_into(bytes, env)?;
        Ok(world)
    }

    /// Like [`Self::decode`] into this world, reusing its buffers (the per-job path of the kernel).
    pub fn decode_into(&mut self, bytes: &[u8], env: &ExecEnv) -> Res<()> {
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(snap("frame exceeds budget"));
        }
        let wire_version = bytes.get(4).copied();
        let bytes = if matches!(wire_version, Some(2 | 3)) {
            const V3_STRUCTURE_MARKER_OFFSET: usize = 47 + 2 * size_of::<i64>();
            let structure_phase = wire_version == Some(2) || bytes.get(V3_STRUCTURE_MARKER_OFFSET) == Some(&1);
            let digest_failure = |detail: &str| {
                if structure_phase {
                    ExecError::StructureReference(detail.into())
                } else {
                    snap(detail)
                }
            };
            let (length_error, digest_error) = if wire_version == Some(2) {
                ("v2 digest length", "v2 digest mismatch")
            } else {
                ("v3 digest length", "v3 digest mismatch")
            };
            let end = bytes
                .len()
                .checked_sub(32)
                .filter(|&end| end >= 5)
                .ok_or_else(|| digest_failure(length_error))?;
            let (payload, digest) = bytes.split_at(end);
            if crate::features::sha256::digest_zeroed(payload, 0, 0) != digest {
                return Err(digest_failure(digest_error));
            }
            payload
        } else {
            bytes
        };
        let mut r = Reader { bytes, offset: 0 };
        if r.int()? as u32 != SNAPSHOT_MAGIC {
            return Err(snap("header"));
        }
        let version = r.byte()?;
        if !matches!(version, 1..=3) {
            return Err(snap("header"));
        }
        let cx = r.int()?;
        let cz = r.int()?;
        let min_section = r.int()?;
        let sections = usize::from(r.byte()?);
        if sections == 0 || sections > 64 {
            return Err(snap("section count"));
        }
        let seed = r.long()?;
        r.long()?; // game time
        r.long()?; // sub-tick count
        let sea_level = r.int()?;
        let flags = r.byte()?;
        let light_replay_init = flags & FLAG_LIGHT_REPLAY != 0;
        let light_replay_features = flags & FLAG_LIGHT_REPLAY_FEATURES != 0;
        let min_y = min_section.checked_mul(16).ok_or_else(|| snap("min y"))?;
        let height = sections as i32 * 16;
        min_y.checked_add(height).ok_or_else(|| snap("y range"))?;
        cx.checked_mul(16)
            .and_then(|x| x.checked_sub(16))
            .and_then(|x| x.checked_add(48))
            .ok_or_else(|| snap("chunk x"))?;
        cz.checked_mul(16)
            .and_then(|z| z.checked_sub(16))
            .and_then(|z| z.checked_add(48))
            .ok_or_else(|| snap("chunk z"))?;
        let (region_random, has_structure_phase) = if version == 3 {
            let lo = r.long()?;
            let hi = r.long()?;
            if (lo | hi) == 0 {
                return Err(snap("zero region random state"));
            }
            let has_structure_phase = match r.byte()? {
                0 => false,
                1 => true,
                _ => return Err(snap("region random phase marker")),
            };
            let source = gaius_noise::random::XoroshiroRandom::from_parts(lo, hi);
            let random = crate::features::random::XoroshiroRandomSource::from_source(source);
            (Some(random), has_structure_phase)
        } else {
            (None, version == 2)
        };
        let suffix_from = if has_structure_phase {
            r.ancient_city_suffix(cx, cz, min_y, height, flags)
                .map_err(|error| match error {
                    ExecError::Snapshot(detail) => ExecError::StructureReference(detail),
                    other => other,
                })?
        } else {
            KERNEL_FROM_STEP
        };
        let digest = crate::features::sha256::digest_zeroed(&seed.to_le_bytes(), 8, 0);
        self.biome_zoom_seed = i64::from_le_bytes([
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
        ]);
        self.cx = cx;
        self.cz = cz;
        self.min_y = min_y;
        self.height = height;
        self.nsec = sections;
        self.sea_level = sea_level;
        self.seed = seed;
        self.air = env.air;
        self.void_air = env.void_air;
        self.tables = Arc::clone(&env.tables);
        self.biomes.clear();
        self.biomes.resize(144 * (height as usize / 4), 0);
        self.reset_core(None);
        let tables = Arc::clone(&self.tables);
        let hm_bits = (32 - (height as u32).leading_zeros()) as usize;
        let hm_per = 64 / hm_bits;
        let mut palette: Vec<u32> = Vec::with_capacity(64);
        let mut pal: Vec<StateId> = Vec::with_capacity(64);
        let mut weight: Vec<bool> = Vec::with_capacity(64);
        let mut status = [0u8; 9];
        let nsec = self.nsec;
        let biomes = &mut self.biomes;
        let core = self.core.get_mut();
        core.secs.reserve(9 * nsec);
        for chunk in 0..9usize {
            status[chunk] = r.byte()?;
            if status[chunk] >= STATUS_COUNT {
                return Err(snap("chunk status"));
            }
            let mask = r.byte()?;
            if mask & !63 != 0 {
                return Err(snap("heightmap mask"));
            }
            for kind in 0..HM_COUNT {
                if mask & (1 << kind) == 0 {
                    continue;
                }
                let words = r.words(256)?;
                if words.len() / 8 != 256usize.div_ceil(hm_per) {
                    return Err(snap("heightmap length"));
                }
                let mut map = Vec::with_capacity(256);
                let value_mask = (1u64 << hm_bits) - 1;
                'outer: for w in words.as_chunks::<8>().0 {
                    let mut v = u64::from_le_bytes(*w);
                    for _ in 0..hm_per {
                        if map.len() == 256 {
                            break 'outer;
                        }
                        let value = (v & value_mask) as i32;
                        v >>= hm_bits;
                        if value > height {
                            return Err(snap("heightmap value"));
                        }
                        map.push(min_y + value);
                    }
                }
                core.maps[chunk * HM_COUNT + kind] = Some(map);
            }
            let (ox, oz) = ((chunk % 3) * 16, (chunk / 3) * 16);
            for section in 0..sections {
                let (bits, words) = r.container_head(SECTION, &mut palette)?;
                pal.clear();
                weight.clear();
                for &g in &palette {
                    let id = StateId::try_from(g).map_err(|_| snap("state id"))?;
                    weight.push(!tables.is_air(id) && usize::from(id) < tables.flags.len());
                    env.state(id)?;
                    pal.push(id);
                }
                let sec = match words {
                    None => Sec {
                        uniform: pal[0],
                        dense: NO_DENSE,
                        non_empty: if weight[0] { SECTION as u16 } else { 0 },
                        dirty: false,
                        orig_uniform: pal[0],
                        orig_dense: NO_DENSE,
                    },
                    Some(words) => {
                        let slot = (core.store.len() / SECTION) as u32;
                        let start = core.store.len();
                        core.store.resize(start + SECTION, 0);
                        let heavy = unpack_through(words, bits, &pal, &weight, &mut core.store[start..start + SECTION])
                            .ok_or_else(|| snap("palette index"))?;
                        Sec {
                            uniform: pal[0],
                            dense: slot,
                            non_empty: heavy as u16,
                            dirty: false,
                            orig_uniform: pal[0],
                            orig_dense: NO_DENSE,
                        }
                    }
                };
                core.secs.push(sec);
                // section order inside the chunk is bottom to top; the window position is only used by readers
                let _ = (ox, oz);
                let (bbits, bwords) = r.container_head(64, &mut palette)?;
                for &g in &palette {
                    if env.biome_index(g).is_none() {
                        return Err(snap("biome id not in FBIO"));
                    }
                }
                let mut quarts = [0u16; 64];
                match bwords {
                    None => quarts.fill(u16::try_from(palette[0]).map_err(|_| snap("biome id"))?),
                    Some(words) => {
                        let per = 64 / bbits;
                        let mask = (1u64 << bbits) - 1;
                        let mut i = 0;
                        for w in words.as_chunks::<8>().0 {
                            let mut v = u64::from_le_bytes(*w);
                            let end = (i + per).min(64);
                            while i < end {
                                let g = *palette.get((v & mask) as usize).ok_or_else(|| snap("palette index"))?;
                                quarts[i] = u16::try_from(g).map_err(|_| snap("biome id"))?;
                                v >>= bbits;
                                i += 1;
                            }
                        }
                    }
                }
                for (i, &q) in quarts.iter().enumerate() {
                    let (bx, bz, by) = (i & 3, (i >> 2) & 3, i >> 4);
                    let at = ((section * 4 + by) * 12 + (chunk / 3) * 4 + bz) * 12 + (chunk % 3) * 4 + bx;
                    biomes[at] = q;
                }
            }
            let entities = r.count()?;
            if entities > bytes.len() / 14 {
                return Err(snap("entity count"));
            }
            for _ in 0..entities {
                r.take(12)?;
                if r.byte()? > 1 {
                    return Err(snap("entity kind"));
                }
                let n = r.count()?;
                r.take(n)?;
            }
            for kind in 0..2u8 {
                let ticks = r.count()?;
                if ticks > bytes.len() / 18 {
                    return Err(snap("tick count"));
                }
                for _ in 0..ticks {
                    let id = u32::try_from(r.count()?).map_err(|_| snap("tick type"))?;
                    let b = r.take(17)?;
                    let x = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    let y = i32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                    let z = i32::from_le_bytes([b[8], b[9], b[10], b[11]]);
                    core.existing.push((kind, id, x, y, z));
                }
            }
        }
        if r.offset != bytes.len() {
            return Err(snap("trailing bytes"));
        }
        self.status = status;
        self.suffix_from = suffix_from;
        core.region_random = region_random;
        let mut mask: u16 = 0;
        for (k, &s) in status.iter().enumerate() {
            if (light_replay_init && s == STATUS_INITIALIZE_LIGHT)
                || (light_replay_features && k != 4 && s == STATUS_FEATURES)
            {
                mask |= 1u16 << k;
            }
        }
        self.light_replay_init_flag = light_replay_init;
        self.light_replay_mask = mask;
        self.light_replay = mask != 0;
        core.light_writes.clear();
        core.brightness_reads.clear();
        Ok(())
    }

    pub(super) fn light_replay(&self) -> bool {
        self.light_replay
    }

    pub(super) fn is_light_replay_chunk(&self, chunk: usize) -> bool {
        chunk < 9 && (self.light_replay_mask & (1u16 << chunk)) != 0
    }

    pub(super) fn light_replay_supported(&self) -> bool {
        self.light_replay_init_flag && self.status.iter().all(|&s| s <= STATUS_INITIALIZE_LIGHT)
    }

    pub(super) fn record_brightness_read(&self, pos: BlockPos, block_light: bool) {
        if self.light_replay {
            self.core.borrow_mut().brightness_reads.push((pos, block_light));
        }
    }

    /// Whether any of the nine chunks is at or after `INITIALIZE_LIGHT`.
    pub fn has_lit_chunk(&self) -> bool {
        self.status.iter().any(|&s| s >= STATUS_INITIALIZE_LIGHT)
    }
}
