//! The `FDF1` diff frame: what a job changed in the nine-chunk window, in the layout the Java installer
//! (`FeaturesCodec263.installDiff`) reads, plus a structural validator that mirrors `FeaturesCodec263.validateDiff`.
//!
//! Java side: `FeaturesCodec263`.
//!
//! Layout (little endian, `vi` = LEB128): `magic u32 "FDF1", version u8, cx i32, cz i32, rngDraws i64`, then nine chunk
//! records (z-major): `vi sections` of `vi index, u8 mode` with mode 0 = `vi n, (u16 voxel, vi state)*` (voxel =
//! `y << 8 | z << 4 | x`, ascending) and mode 1 = a whole palette container (`vi palette, vi id*, u8 bits, [vi longs,
//! i64*]`); `u8 heightmap mask` and per set bit (type ordinal order) `vi longs, i64*`; `vi block entity ops` of
//! `u8 op, i32 x y z, [vi len, nbt]`; `vi post marks` of `i32 x y z`; `vi block ticks` and `vi fluid ticks` of
//! `vi id, i32 x y z, u8 priority`; and after the ninth chunk the point-of-interest log `vi n` of `i32 x y z, vi old,
//! vi new`.

use super::world::{BeOp, Core, Sec, SnapshotWorld, Tick, WorldView, NO_DENSE, SECTION};
use super::{ExecError, Res, HM_COUNT};
use crate::features::pos::BlockPos;
use crate::features::random::mutant;

pub const DIFF_MAGIC: u32 = 0x3146_4446;
const VERSION: u8 = 1;
/// A section with at least this many changed voxels is sent whole (like `FeaturesCodec263.encodeDiff`).
pub const WHOLE_SECTION_VOXELS: usize = 256;
/// The largest palette a whole section may carry (above it the block-state strategy would switch to the global
/// palette width, which this encoder does not produce: such a section is sent as a voxel list).
const MAX_WHOLE_PALETTE: usize = 256;

/// What an encode produced, for the report of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffStats {
    pub changed_sections: usize,
    pub whole_sections: usize,
    pub voxels: usize,
    pub heightmaps: usize,
    pub primed: usize,
    pub be_ops: usize,
    pub post_marks: usize,
    pub block_ticks: usize,
    pub fluid_ticks: usize,
    pub poi: usize,
    /// Sections written to without a net change (`spuriousSections`).
    pub spurious: usize,
}

struct Out {
    b: Vec<u8>,
}

impl Out {
    fn u8(&mut self, v: u8) {
        self.b.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn vi(&mut self, v: u32) {
        let mut v = v;
        while v & !0x7f != 0 {
            self.b.push((v & 0x7f) as u8 | 0x80);
            v >>= 7;
        }
        self.b.push(v as u8);
    }
    fn pos(&mut self, p: BlockPos) {
        self.i32(p.x);
        self.i32(p.y);
        self.i32(p.z);
    }
}

/// `NbtIo.write` of `{x, y, z, id: "DUMMY"}` (the block entity marker of a proto chunk), entry order x, y, z, id.
pub fn dummy_block_entity_nbt(pos: BlockPos) -> Vec<u8> {
    let mut b = vec![0x0a, 0, 0];
    for (name, v) in [(b'x', pos.x), (b'y', pos.y), (b'z', pos.z)] {
        b.extend_from_slice(&[0x03, 0, 1, name]);
        b.extend_from_slice(&v.to_be_bytes());
    }
    b.extend_from_slice(&[0x08, 0, 2, b'i', b'd', 0, 5]);
    b.extend_from_slice(b"DUMMY");
    b.push(0);
    b
}

/// `NbtIo.write` of `BeehiveBlockEntity.saveWithFullMetadata` with `bees`: root entries in the `HashMap<String, Tag>` order
/// of the 26.3 compound (`components`, `x`, `y`, `z`, `id`, `bees`), each bee `{ticks_in_hive, entity_data, min_ticks_in_hive}`.
pub fn beehive_entity_nbt(pos: BlockPos, bee_ticks: &[i32]) -> Vec<u8> {
    let mut b = vec![0x0a, 0, 0];
    b.extend_from_slice(&[0x0a, 0, 10]);
    b.extend_from_slice(b"components");
    b.push(0);
    for (name, v) in [(b'x', pos.x), (b'y', pos.y), (b'z', pos.z)] {
        b.extend_from_slice(&[0x03, 0, 1, name]);
        b.extend_from_slice(&v.to_be_bytes());
    }
    b.extend_from_slice(&[0x08, 0, 2, b'i', b'd', 0, 17]);
    b.extend_from_slice(b"minecraft:beehive");
    b.extend_from_slice(&[0x09, 0, 4]);
    b.extend_from_slice(b"bees");
    b.push(0x0a);
    b.extend_from_slice(&(bee_ticks.len() as i32).to_be_bytes());
    for t in bee_ticks {
        b.extend_from_slice(&[0x03, 0, 13]);
        b.extend_from_slice(b"ticks_in_hive");
        b.extend_from_slice(&t.to_be_bytes());
        b.extend_from_slice(&[0x0a, 0, 11]);
        b.extend_from_slice(b"entity_data");
        b.extend_from_slice(&[0x08, 0, 2, b'i', b'd', 0, 13]);
        b.extend_from_slice(b"minecraft:bee");
        b.push(0);
        b.extend_from_slice(&[0x03, 0, 17]);
        b.extend_from_slice(b"min_ticks_in_hive");
        b.extend_from_slice(&600i32.to_be_bytes());
        b.push(0);
    }
    b.push(0);
    b
}

fn ceil_log2(n: usize) -> usize {
    (usize::BITS - (n - 1).leading_zeros()) as usize
}

fn dense(core: &Core, slot: u32) -> Option<&[u16]> {
    (slot != NO_DENSE).then(|| &core.store[slot as usize * SECTION..(slot as usize + 1) * SECTION])
}

impl SnapshotWorld {
    /// Encodes the changes of the job as an `FDF1` frame. `rng_draws` is the value of the header's draw counter.
    pub fn encode_diff(&self, rng_draws: i64) -> Res<(Vec<u8>, DiffStats)> {
        let core = self.core();
        let (cx, cz) = self.chunk();
        let nsec = self.sections();
        let mut stats = DiffStats::default();
        let mut out = Out {
            b: Vec::with_capacity(64 * 1024),
        };
        out.b.extend_from_slice(&DIFF_MAGIC.to_le_bytes());
        out.u8(VERSION);
        out.i32(cx);
        out.i32(cz);
        out.i64(rng_draws);
        // changed sections per chunk, ordered by section index
        let mut per_chunk: Vec<Vec<usize>> = vec![Vec::new(); 9];
        for &d in &core.dirty {
            let d = d as usize;
            per_chunk[d / nsec].push(d);
        }
        for list in &mut per_chunk {
            list.sort_unstable();
        }
        for chunk in 0..9usize {
            self.encode_sections(&core, &per_chunk[chunk], chunk, &mut out, &mut stats)?;
            self.encode_heightmaps(&core, chunk, &mut out, &mut stats)?;
            // block entity operations in call order
            let ops: &[BeOp] = if mutant("diff-drops-block-entity-ops") {
                &[]
            } else {
                &core.be_ops[chunk]
            };
            out.vi(ops.len() as u32);
            for op in ops {
                match op {
                    BeOp::SetDummy(p) => {
                        out.u8(0);
                        out.pos(*p);
                        let nbt = dummy_block_entity_nbt(*p);
                        out.vi(nbt.len() as u32);
                        out.b.extend_from_slice(&nbt);
                    }
                    BeOp::Remove(p) => {
                        out.u8(2);
                        out.pos(*p);
                    }
                    BeOp::Beehive { pos, n, ticks } => {
                        out.u8(1);
                        out.pos(*pos);
                        let nbt = beehive_entity_nbt(*pos, &ticks[..usize::from(*n)]);
                        out.vi(nbt.len() as u32);
                        out.b.extend_from_slice(&nbt);
                    }
                }
            }
            stats.be_ops += ops.len();
            let marks = &core.post_marks[chunk];
            out.vi(marks.len() as u32);
            for p in marks {
                out.pos(*p);
            }
            stats.post_marks += marks.len();
            let mut blocks: Vec<Tick> = core.new_block_ticks[chunk].clone();
            if mutant("diff-ticks-reversed") {
                blocks.reverse();
            }
            for list in [&blocks, &core.new_fluid_ticks[chunk]] {
                out.vi(list.len() as u32);
                for t in list.iter() {
                    out.vi(t.id);
                    out.pos(t.pos);
                    out.u8(t.priority);
                }
            }
            stats.block_ticks += blocks.len();
            stats.fluid_ticks += core.new_fluid_ticks[chunk].len();
        }
        out.vi(core.poi.len() as u32);
        for e in &core.poi {
            out.pos(e.pos);
            out.vi(u32::from(e.old));
            out.vi(u32::from(e.new));
        }
        stats.poi = core.poi.len();
        if self.light_replay() {
            // An optional trailer. The footer gives the exact end of the ordinary diff.
            let base_len = out.b.len() as u32;
            out.vi(core.light_writes.len() as u32);
            for &(pos, state, region_write) in &core.light_writes {
                out.pos(pos);
                out.vi(u32::from(state));
                out.u8(u8::from(region_write));
            }
            out.vi(core.brightness_reads.len() as u32);
            for &(pos, block_light) in &core.brightness_reads {
                out.pos(pos);
                out.u8(u8::from(block_light));
            }
            out.b.extend_from_slice(&base_len.to_le_bytes());
            out.b.extend_from_slice(b"FLR1");
        }
        Ok((out.b, stats))
    }

    fn encode_sections(
        &self,
        core: &Core,
        list: &[usize],
        chunk: usize,
        out: &mut Out,
        stats: &mut DiffStats,
    ) -> Res<()> {
        let nsec = self.sections();
        let mut records: Vec<(usize, Vec<u16>, Vec<u16>)> = Vec::new();
        for &sec in list {
            let s: &Sec = &core.secs[sec];
            let mut idx: Vec<u16> = Vec::new();
            let mut val: Vec<u16> = Vec::new();
            let now = dense(core, s.dense);
            let was = dense(core, s.orig_dense);
            match (now, was) {
                (Some(a), Some(b)) => {
                    for (i, (x, y)) in a.iter().zip(b).enumerate() {
                        if x != y {
                            idx.push(i as u16);
                            val.push(*x);
                        }
                    }
                }
                _ => {
                    for i in 0..SECTION {
                        let a = now.map_or(s.uniform, |d| d[i]);
                        let b = was.map_or(s.orig_uniform, |d| d[i]);
                        if a != b {
                            idx.push(i as u16);
                            val.push(a);
                        }
                    }
                }
            }
            if idx.is_empty() && !mutant("diff-keeps-unchanged-sections") {
                stats.spurious += 1;
                continue;
            }
            if mutant("diff-voxel-order-reversed") {
                idx.reverse();
                val.reverse();
            }
            records.push((sec % nsec, idx, val));
        }
        if mutant("diff-section-order-reversed") {
            records.reverse();
        }
        out.vi(records.len() as u32);
        for (index, idx, val) in records {
            out.vi(index as u32);
            let sec = &core.secs[chunk * nsec + index];
            stats.changed_sections += 1;
            stats.voxels += idx.len();
            let whole = idx.len() >= WHOLE_SECTION_VOXELS + usize::from(mutant("audit-whole-threshold-257"))
                && !mutant("diff-never-whole-sections");
            if whole {
                if let Some(c) = self.whole_section(core, sec) {
                    out.u8(1);
                    out.b.extend_from_slice(&c);
                    stats.whole_sections += 1;
                    continue;
                }
            }
            out.u8(0);
            out.vi(idx.len() as u32);
            for (i, v) in idx.iter().zip(&val) {
                out.u16(*i);
                out.vi(u32::from(*v));
            }
        }
        Ok(())
    }

    /// The palette container record of a section's final content, or `None` when its palette is too large.
    fn whole_section(&self, core: &Core, s: &Sec) -> Option<Vec<u8>> {
        let now = dense(core, s.dense);
        let mut palette: Vec<u16> = Vec::new();
        let mut index = vec![0u16; SECTION];
        // state id -> palette slot of this section (a direct table: no hashing in the hot loop)
        let mut seen = vec![u16::MAX; self.state_count()];
        for (i, slot) in index.iter_mut().enumerate() {
            let v = now.map_or(s.uniform, |d| d[i]);
            let at = match seen.get_mut(usize::from(v)) {
                Some(entry) if *entry != u16::MAX => *entry,
                Some(entry) => {
                    *entry = palette.len() as u16;
                    palette.push(v);
                    *entry
                }
                None => return None,
            };
            *slot = at;
            if palette.len() > MAX_WHOLE_PALETTE {
                return None;
            }
        }
        let mut c = Out { b: Vec::new() };
        c.vi(palette.len() as u32);
        for &p in &palette {
            c.vi(u32::from(p));
        }
        if palette.len() == 1 {
            c.u8(0);
            return Some(c.b);
        }
        let bits = ceil_log2(palette.len()).max(4);
        let per = 64 / bits;
        let words = SECTION.div_ceil(per);
        c.u8(bits as u8);
        c.vi(words as u32);
        for w in 0..words {
            let mut v = 0u64;
            for k in 0..per {
                if let Some(&ix) = index.get(w * per + k) {
                    v |= u64::from(ix) << (k * bits);
                }
            }
            c.i64(v as i64);
        }
        Some(c.b)
    }

    fn encode_heightmaps(&self, core: &Core, chunk: usize, out: &mut Out, stats: &mut DiffStats) -> Res<()> {
        let height = self.height();
        let bits = (32 - (height as u32).leading_zeros()) as usize;
        let per = 64 / bits;
        let words = 256usize.div_ceil(per);
        let min_y = self.min_y();
        let mut mask = 0u8;
        let mut maps: Vec<(usize, &Vec<i32>)> = Vec::new();
        for kind in 0..HM_COUNT {
            let slot = chunk * HM_COUNT + kind;
            if !core.map_touched[slot] {
                continue;
            }
            let Some(now) = &core.maps[slot] else { continue };
            let changed = match &core.map_orig[slot] {
                None => {
                    stats.primed += 1;
                    true
                }
                Some(before) => before != now,
            };
            if changed && !mutant("diff-drops-heightmaps") {
                mask |= 1 << kind;
                maps.push((kind, now));
            }
        }
        out.u8(mask);
        for (_, map) in maps {
            out.vi(words as u32);
            for w in 0..words {
                let mut v = 0u64;
                for k in 0..per {
                    if let Some(&y) = map.get(w * per + k) {
                        let stored = i64::from(y) - i64::from(min_y);
                        if !(0..=i64::from(height)).contains(&stored) {
                            return Err(ExecError::Bound("heightmap value outside the column".into()));
                        }
                        v |= (stored as u64) << (k * bits);
                    }
                }
                out.i64(v as i64);
            }
            stats.heightmaps += 1;
        }
        Ok(())
    }
}

/// One section record of a parsed diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParsedSection {
    /// `(voxel index, state)` in frame order.
    Voxels(Vec<(u16, u16)>),
    /// The whole section, 4096 states in voxel order, expanded from the container.
    Whole(Vec<u16>),
    /// A whole section holding one state (a container with a single palette entry and no storage).
    Uniform(u16),
}

/// The records of one chunk of a parsed diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedChunk {
    pub sections: Vec<(usize, ParsedSection)>,
    /// `(type ordinal, raw longs)`.
    pub maps: Vec<(usize, Vec<u64>)>,
    /// `(op, pos, payload)`.
    pub be: Vec<(u8, BlockPos, Vec<u8>)>,
    pub post: Vec<BlockPos>,
    /// `(registry id, pos, priority)`.
    pub block_ticks: Vec<(u32, BlockPos, u8)>,
    pub fluid_ticks: Vec<(u32, BlockPos, u8)>,
}

/// A fully parsed `FDF1` frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedDiff {
    pub cx: i32,
    pub cz: i32,
    pub draws: i64,
    pub chunks: Vec<ParsedChunk>,
    pub poi: Vec<(BlockPos, u16, u16)>,
}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

fn bad_frame(m: &str) -> ExecError {
    ExecError::Snapshot(format!("FDF1: {m}"))
}

impl Rd<'_> {
    fn take(&mut self, n: usize) -> Res<&[u8]> {
        let end = self.at.checked_add(n).ok_or_else(|| bad_frame("length"))?;
        let s = self.b.get(self.at..end).ok_or_else(|| bad_frame("truncated"))?;
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Res<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn i32(&mut self) -> Res<i32> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i64(&mut self) -> Res<i64> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn vi(&mut self) -> Res<usize> {
        let mut n = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8()?;
            if shift == 28 && b & 0xf0 != 0 {
                return Err(bad_frame("varint"));
            }
            n |= u32::from(b & 127) << shift;
            if b & 128 == 0 {
                return Ok(n as usize);
            }
        }
        Err(bad_frame("varint"))
    }
    fn pos(&mut self) -> Res<BlockPos> {
        Ok(BlockPos::new(self.i32()?, self.i32()?, self.i32()?))
    }
    /// A count that must fit in the rest of the frame at `unit` bytes per entry.
    fn count(&mut self, unit: usize) -> Res<usize> {
        let n = self.vi()?;
        if n.checked_mul(unit).is_none_or(|bytes| bytes > self.b.len() - self.at) {
            return Err(bad_frame("count"));
        }
        Ok(n)
    }
}

/// Validates the optional initialized-light trailer and returns the ordinary diff bytes.
fn diff_body(bytes: &[u8]) -> Res<&[u8]> {
    if !bytes.ends_with(b"FLR1") || bytes.len() < 8 {
        return Ok(bytes);
    }
    let footer = bytes.len() - 8;
    let offset = u32::from_le_bytes(bytes[footer..footer + 4].try_into().unwrap()) as usize;
    if !(21..footer).contains(&offset) {
        return Err(bad_frame("FLR1 offset"));
    }
    let mut r = Rd {
        b: &bytes[offset..footer],
        at: 0,
    };
    for _ in 0..r.count(14)? {
        r.pos()?;
        u16::try_from(r.vi()?).map_err(|_| bad_frame("FLR1 state id"))?;
        if r.u8()? > 1 {
            return Err(bad_frame("FLR1 write mode"));
        }
    }
    for _ in 0..r.count(13)? {
        r.pos()?;
        if r.u8()? > 1 {
            return Err(bad_frame("FLR1 light read mode"));
        }
    }
    if r.at != r.b.len() {
        return Err(bad_frame("FLR1 trailing bytes"));
    }
    Ok(&bytes[..offset])
}

/// Parses an `FDF1` frame completely (every section expanded); malformed input is an error.
pub fn parse_diff(bytes: &[u8]) -> Res<ParsedDiff> {
    let bytes = diff_body(bytes)?;
    let mut r = Rd { b: bytes, at: 0 };
    if r.i32()? as u32 != DIFF_MAGIC || r.u8()? != VERSION {
        return Err(bad_frame("header"));
    }
    let mut d = ParsedDiff {
        cx: r.i32()?,
        cz: r.i32()?,
        draws: r.i64()?,
        ..ParsedDiff::default()
    };
    for _ in 0..9 {
        let mut c = ParsedChunk::default();
        for _ in 0..r.count(2)? {
            let index = r.vi()?;
            let section = if r.u8()? == 0 {
                let n = r.count(3)?;
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push((r.u16()?, u16::try_from(r.vi()?).map_err(|_| bad_frame("state id"))?));
                }
                ParsedSection::Voxels(list)
            } else {
                let n = r.count(1)?;
                let mut palette = Vec::with_capacity(n);
                for _ in 0..n {
                    palette.push(u16::try_from(r.vi()?).map_err(|_| bad_frame("state id"))?);
                }
                let first = *palette.first().ok_or_else(|| bad_frame("empty palette"))?;
                let bits = usize::from(r.u8()?);
                match 64usize.checked_div(bits) {
                    None => ParsedSection::Uniform(first),
                    Some(per) => {
                        let words = r.count(8)?;
                        if words != SECTION.div_ceil(per) || (1u64 << bits) < n as u64 {
                            return Err(bad_frame("container storage"));
                        }
                        let mut raw = Vec::with_capacity(words);
                        for _ in 0..words {
                            raw.push(r.i64()? as u64);
                        }
                        let mut states = vec![first; SECTION];
                        for (i, s) in states.iter_mut().enumerate() {
                            let ix = ((raw[i / per] >> ((i % per) * bits)) & ((1u64 << bits) - 1)) as usize;
                            *s = *palette.get(ix).ok_or_else(|| bad_frame("palette index"))?;
                        }
                        ParsedSection::Whole(states)
                    }
                }
            };
            c.sections.push((index, section));
        }
        let mask = r.u8()?;
        for t in 0..8 {
            if mask & (1 << t) != 0 {
                let n = r.count(8)?;
                let mut longs = Vec::with_capacity(n);
                for _ in 0..n {
                    longs.push(r.i64()? as u64);
                }
                c.maps.push((t, longs));
            }
        }
        for _ in 0..r.count(13)? {
            let op = r.u8()?;
            let p = r.pos()?;
            let payload = if op == 2 {
                Vec::new()
            } else {
                let n = r.vi()?;
                r.take(n)?.to_vec()
            };
            c.be.push((op, p, payload));
        }
        for _ in 0..r.count(12)? {
            c.post.push(r.pos()?);
        }
        for pass in 0..2 {
            let n = r.count(14)?;
            let mut list = Vec::with_capacity(n);
            for _ in 0..n {
                let id = u32::try_from(r.vi()?).map_err(|_| bad_frame("tick type"))?;
                let p = r.pos()?;
                list.push((id, p, r.u8()?));
            }
            if pass == 0 {
                c.block_ticks = list;
            } else {
                c.fluid_ticks = list;
            }
        }
        d.chunks.push(c);
    }
    for _ in 0..r.count(14)? {
        let p = r.pos()?;
        let old = u16::try_from(r.vi()?).map_err(|_| bad_frame("state id"))?;
        d.poi
            .push((p, old, u16::try_from(r.vi()?).map_err(|_| bad_frame("state id"))?));
    }
    if r.at != bytes.len() {
        return Err(bad_frame("trailing bytes"));
    }
    Ok(d)
}

/// One line per item, the text the JVM oracle compares (`FeaturesCompareKernel263.canonicalDiff`): whole sections are
/// expanded, so two frames that describe the same change compare equal whatever palette order they chose. The header's
/// random draw count is not part of the world and is left out.
pub fn canonical_text(bytes: &[u8]) -> Res<String> {
    use core::fmt::Write;
    let d = parse_diff(bytes)?;
    let mut out = String::new();
    let _ = writeln!(out, "magic {DIFF_MAGIC:x} v{VERSION}");
    let _ = writeln!(out, "chunk {} {}", d.cx, d.cz);
    for (k, c) in d.chunks.iter().enumerate() {
        for (index, section) in &c.sections {
            match section {
                ParsedSection::Voxels(list) => {
                    let _ = write!(out, "S {k} {index} 0 {}", list.len());
                    for (i, v) in list {
                        let _ = write!(out, " {i}:{v}");
                    }
                }
                ParsedSection::Uniform(state) => {
                    let _ = write!(out, "S {k} {index} 1 uniform {state}");
                }
                ParsedSection::Whole(states) => {
                    let _ = write!(out, "S {k} {index} 1");
                    for (i, v) in states.iter().enumerate() {
                        let _ = write!(out, "{}{v}", if i == 0 { " " } else { "," });
                    }
                }
            }
            out.push('\n');
        }
        for (t, longs) in &c.maps {
            let _ = write!(out, "H {k} {t} {}", longs.len());
            for l in longs {
                let _ = write!(out, " {l:x}");
            }
            out.push('\n');
        }
        for (op, p, payload) in &c.be {
            let _ = write!(out, "B {k} {op} {} {} {}", p.x, p.y, p.z);
            if *op != 2 {
                out.push(' ');
                for b in payload {
                    let _ = write!(out, "{b:02x}");
                }
            }
            out.push('\n');
        }
        for p in &c.post {
            let _ = writeln!(out, "M {k} {} {} {}", p.x, p.y, p.z);
        }
        for (pass, list) in [&c.block_ticks, &c.fluid_ticks].into_iter().enumerate() {
            for (id, p, prio) in list {
                let _ = writeln!(out, "T{pass} {k} {id} {} {} {} {prio}", p.x, p.y, p.z);
            }
        }
    }
    for (p, old, new) in &d.poi {
        let _ = writeln!(out, "P {} {} {} {old} {new}", p.x, p.y, p.z);
    }
    Ok(out)
}

/// A parsed summary of a frame (the structural check of `validateDiff`, with counts).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffSummary {
    pub cx: i32,
    pub cz: i32,
    pub rng_draws: i64,
    pub sections: usize,
    pub voxels: usize,
    pub heightmaps: usize,
    pub be_ops: usize,
    pub post_marks: usize,
    pub block_ticks: usize,
    pub fluid_ticks: usize,
    pub poi: usize,
}

/// Structural validation of a frame end to end (nothing is installed from an invalid frame).
pub fn validate_diff(bytes: &[u8]) -> Res<DiffSummary> {
    let bytes = diff_body(bytes)?;
    struct R<'a> {
        b: &'a [u8],
        at: usize,
    }
    fn bad(m: &str) -> ExecError {
        ExecError::Snapshot(format!("FDF1: {m}"))
    }
    impl R<'_> {
        fn take(&mut self, n: usize) -> Res<&[u8]> {
            let end = self.at.checked_add(n).ok_or_else(|| bad("length"))?;
            let s = self.b.get(self.at..end).ok_or_else(|| bad("truncated"))?;
            self.at = end;
            Ok(s)
        }
        fn u8(&mut self) -> Res<u8> {
            Ok(self.take(1)?[0])
        }
        fn i32(&mut self) -> Res<i32> {
            let b = self.take(4)?;
            Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }
        fn i64(&mut self) -> Res<i64> {
            let b = self.take(8)?;
            Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
        }
        fn vi(&mut self) -> Res<usize> {
            let mut n = 0u32;
            for shift in (0..35).step_by(7) {
                let b = self.u8()?;
                if shift == 28 && b & 0xf0 != 0 {
                    return Err(bad("varint"));
                }
                n |= u32::from(b & 127) << shift;
                if b & 128 == 0 {
                    return Ok(n as usize);
                }
            }
            Err(bad("varint"))
        }
    }
    let mut r = R { b: bytes, at: 0 };
    if r.i32()? as u32 != DIFF_MAGIC || r.u8()? != VERSION {
        return Err(bad("header"));
    }
    let mut s = DiffSummary {
        cx: r.i32()?,
        cz: r.i32()?,
        rng_draws: r.i64()?,
        ..DiffSummary::default()
    };
    for _ in 0..9 {
        let n_sec = r.vi()?;
        for _ in 0..n_sec {
            r.vi()?;
            if r.u8()? == 0 {
                let n = r.vi()?;
                for _ in 0..n {
                    r.take(2)?;
                    r.vi()?;
                }
                s.voxels += n;
            } else {
                let n = r.vi()?;
                for _ in 0..n {
                    r.vi()?;
                }
                let bits = usize::from(r.u8()?);
                if bits != 0 {
                    let count = r.vi()?;
                    r.take(count.checked_mul(8).ok_or_else(|| bad("length"))?)?;
                }
            }
            s.sections += 1;
        }
        let mask = r.u8()?;
        for t in 0..8 {
            if mask & (1 << t) != 0 {
                let count = r.vi()?;
                r.take(count.checked_mul(8).ok_or_else(|| bad("length"))?)?;
                s.heightmaps += 1;
            }
        }
        let n_be = r.vi()?;
        for _ in 0..n_be {
            let op = r.u8()?;
            r.take(12)?;
            if op != 2 {
                let len = r.vi()?;
                r.take(len)?;
            }
        }
        s.be_ops += n_be;
        let n_post = r.vi()?;
        r.take(n_post.checked_mul(12).ok_or_else(|| bad("length"))?)?;
        s.post_marks += n_post;
        for pass in 0..2 {
            let n = r.vi()?;
            for _ in 0..n {
                r.vi()?;
                r.take(13)?;
            }
            if pass == 0 {
                s.block_ticks += n;
            } else {
                s.fluid_ticks += n;
            }
        }
    }
    let n_poi = r.vi()?;
    for _ in 0..n_poi {
        r.take(12)?;
        r.vi()?;
        r.vi()?;
    }
    s.poi = n_poi;
    if r.at != bytes.len() {
        return Err(bad("trailing bytes"));
    }
    Ok(s)
}
