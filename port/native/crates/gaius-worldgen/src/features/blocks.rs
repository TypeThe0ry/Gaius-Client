//! Global block/state tables from the `FBLK` section.
//!
//! Block properties are stored as ordered finite domains. Each state carries
//! one ordinal for every property, so callers can perform mixed-radix
//! `set_value`, lookup and property-copy operations without a vanilla class.
//! State flags are sampled by the Java baker from live vanilla methods.

use super::ir::IrError;
use super::value::StringTable;

/// Shared allocation budget for one complete FEATURES decode.
///
/// Decoders charge retained collection capacity, owned string bytes, and
/// bounded temporary validation buffers before allocating them. Callers that
/// decode multiple sections pass the same budget to every section decoder.
#[derive(Clone, Debug)]
pub struct DecodeBudget {
    used: usize,
    limit: usize,
}

impl Default for DecodeBudget {
    fn default() -> Self {
        Self::new(MAX_DECODE_ALLOCATION_BYTES)
    }
}

impl DecodeBudget {
    pub fn new(limit: usize) -> Self {
        Self {
            used: 0,
            limit: limit.min(MAX_DECODE_ALLOCATION_BYTES),
        }
    }

    pub fn used(&self) -> usize {
        self.used
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn charge(&mut self, bytes: usize, what: &str) -> Result<(), IrError> {
        self.used = self
            .used
            .checked_add(bytes)
            .filter(|&total| total <= self.limit)
            .ok_or_else(|| IrError::at(0, format!("decode allocation budget exceeded by {what}")))?;
        Ok(())
    }

    pub fn charge_items<T>(&mut self, count: usize, what: &str) -> Result<(), IrError> {
        self.charge(
            count
                .checked_mul(core::mem::size_of::<T>())
                .ok_or_else(|| IrError::at(0, format!("decode allocation size overflow for {what}")))?,
            what,
        )
    }
}

pub const MAX_BLOCKS: usize = 65_535;
pub const MAX_STATES: usize = 65_535;
/// Maximum owned Rust allocations for all decoded tables in one image. The wire
/// image remains limited separately; typed tables need bounded room for row
/// storage and cross-reference indexes in addition to their encoded bytes.
pub const MAX_DECODE_ALLOCATION_BYTES: usize = 64 * 1024 * 1024;
const MAX_PROPERTIES: usize = 256;
const MAX_VALUES_PER_PROPERTY: usize = 1 << 16;

pub mod state_flags {
    pub const AIR: u64 = 1 << 0;
    pub const REPLACEABLE: u64 = 1 << 1;
    pub const SOLID: u64 = 1 << 2;
    pub const LIQUID: u64 = 1 << 3;
    pub const HAS_BLOCK_ENTITY: u64 = 1 << 4;
    pub const FULL_COLLISION_BLOCK: u64 = 1 << 5;
    pub const OCCLUSION_FULL_FACE: u64 = 1 << 6;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub name: String,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub registry_id: u32,
    pub name: String,
    /// Simple class name of the block object; keys the `FMET` behaviour rows
    /// ([`FeatureMetadata::behavior_of`](super::coverage::FeatureMetadata::behavior_of)).
    pub class_name: String,
    /// Properties sorted by name (UTF-8 bytes); value names sorted likewise. A state stores one ordinal per
    /// property, the index into that sorted value list.
    pub properties: Vec<Property>,
}

const NO_FLUID: u32 = u32::MAX;

/// One global block state. The per-state property ordinals and the fluid kind name live in the owning
/// [`BlockTable`] (`property_values`, `fluid_kind`) so that a table of tens of thousands of states needs no
/// per-state allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockState {
    pub global_id: u32,
    pub block_index: u32,
    pub flags: u64,
    pub fluid_level: u8,
    /// 18 bits: six faces, in DOWN/UP/NORTH/SOUTH/WEST/EAST order, each with
    /// FULL/CENTER/RIGID sturdiness bits.
    pub sturdy_mask: u32,
    fluid: u32,
    ordinal_start: u32,
}

/// Construction input for [`BlockTable::new`] (owned property ordinals and fluid name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateRow {
    pub global_id: u32,
    pub block_index: u32,
    pub flags: u64,
    pub fluid_kind: Option<String>,
    pub fluid_level: u8,
    /// Property value ordinals in the block's property order.
    pub property_values: Vec<u32>,
    pub sturdy_mask: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockTable {
    pub blocks: Vec<Block>,
    pub states: Vec<BlockState>,
    /// Property ordinals of all states, `blocks[state.block_index].properties.len()` entries per state.
    ordinals: Vec<u32>,
    fluids: Vec<String>,
    /// Per block: offset of its mixed-radix state-id table in `state_ids`.
    state_id_base: Vec<u32>,
    /// For every block, global state ids indexed by the mixed-radix ordinal of the property values (the first
    /// property is the most significant digit).
    state_ids: Vec<u32>,
    /// Block indices sorted by name bytes, for name lookups.
    by_name: Vec<u32>,
}

impl BlockTable {
    /// Builds a table from owned rows and validates all cross references.
    pub fn new(blocks: Vec<Block>, rows: Vec<StateRow>) -> Result<Self, IrError> {
        let mut ordinals = Vec::new();
        let mut fluids: Vec<String> = Vec::new();
        let mut states = Vec::with_capacity(rows.len());
        for row in rows {
            let ordinal_start =
                u32::try_from(ordinals.len()).map_err(|_| IrError::at(0, "state ordinal table exceeds u32"))?;
            ordinals.extend_from_slice(&row.property_values);
            let fluid = match row.fluid_kind {
                None => NO_FLUID,
                Some(name) => match fluids.iter().position(|known| *known == name) {
                    Some(index) => index as u32,
                    None => {
                        fluids.push(name);
                        (fluids.len() - 1) as u32
                    }
                },
            };
            states.push(BlockState {
                global_id: row.global_id,
                block_index: row.block_index,
                flags: row.flags,
                fluid_level: row.fluid_level,
                sturdy_mask: row.sturdy_mask,
                fluid,
                ordinal_start,
            });
        }
        let mut budget = DecodeBudget::default();
        Self::finish(blocks, states, ordinals, fluids, &mut budget)
    }

    fn finish(
        blocks: Vec<Block>,
        states: Vec<BlockState>,
        ordinals: Vec<u32>,
        fluids: Vec<String>,
        budget: &mut DecodeBudget,
    ) -> Result<Self, IrError> {
        let mut table = Self {
            blocks,
            states,
            ordinals,
            fluids,
            state_id_base: Vec::new(),
            state_ids: Vec::new(),
            by_name: Vec::new(),
        };
        validate_blocks(&table)?;
        table.build_state_id_table(budget)?;
        budget.charge_items::<u32>(table.blocks.len(), "block name index")?;
        let mut by_name: Vec<u32> = (0..table.blocks.len() as u32).collect();
        by_name.sort_by(|&left, &right| {
            table.blocks[left as usize]
                .name
                .as_bytes()
                .cmp(table.blocks[right as usize].name.as_bytes())
        });
        table.by_name = by_name;
        Ok(table)
    }

    /// Decodes `FBLK` and validates all cross-references and property ordinals.
    pub fn decode(bytes: &[u8], strings: &StringTable) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        Self::decode_with_budget(bytes, strings, &mut budget)
    }

    /// Decodes `FBLK` using a budget shared with the caller's other sections.
    pub fn decode_with_budget(bytes: &[u8], strings: &StringTable, budget: &mut DecodeBudget) -> Result<Self, IrError> {
        let mut reader = Reader::new(bytes, budget);
        let block_count = reader.count(16, "block count", 65_535)?;
        reader.reserve::<Block>(block_count, "block rows")?;
        let mut blocks = Vec::with_capacity(block_count);
        for _ in 0..block_count {
            let registry_id = reader.u32()?;
            let name = reader.string(strings, "block name")?;
            let class_name = reader.string(strings, "block class name")?;
            let property_count = reader.count(4, "property count", MAX_PROPERTIES)?;
            reader.reserve::<Property>(property_count, "block property rows")?;
            let mut properties = Vec::with_capacity(property_count);
            for _ in 0..property_count {
                let property_name = reader.string(strings, "property name")?;
                let value_count = reader.count(4, "property value count", MAX_VALUES_PER_PROPERTY)?;
                if value_count == 0 {
                    return Err(reader.error("property has no values"));
                }
                reader.reserve::<String>(value_count, "property value rows")?;
                let mut values = Vec::with_capacity(value_count);
                for _ in 0..value_count {
                    values.push(reader.string(strings, "property value")?);
                }
                properties.push(Property {
                    name: property_name,
                    values,
                });
            }
            blocks.push(Block {
                registry_id,
                name,
                class_name,
                properties,
            });
        }
        if blocks.windows(2).any(|pair| pair[0].registry_id >= pair[1].registry_id) {
            return Err(reader.error("blocks are not strictly registry-id sorted"));
        }

        let state_count = reader.count(25, "state count", MAX_STATES)?;
        reader.reserve::<BlockState>(state_count, "block state rows")?;
        let mut states = Vec::with_capacity(state_count);
        let mut ordinals: Vec<u32> = Vec::new();
        let mut fluids: Vec<String> = Vec::new();
        let mut previous_state = None;
        for _ in 0..state_count {
            let global_id = reader.u32()?;
            if previous_state.is_some_and(|previous| previous >= global_id) {
                return Err(reader.error("global state ids are not strictly ascending"));
            }
            previous_state = Some(global_id);
            let block_index = reader.u32()?;
            let block = blocks
                .get(block_index as usize)
                .ok_or_else(|| reader.error("state block index out of range"))?;
            let flags = reader.u64()?;
            let fluid = match reader.u32()? {
                NO_FLUID => NO_FLUID,
                index => {
                    let name = strings
                        .get(index)
                        .ok_or_else(|| reader.error("fluid kind string index out of range"))?;
                    match fluids.iter().position(|known| known == name) {
                        Some(position) => position as u32,
                        None => {
                            reader.budget.charge(name.len(), "fluid kind names")?;
                            fluids.push(name.to_owned());
                            (fluids.len() - 1) as u32
                        }
                    }
                }
            };
            let fluid_level = reader.u8()?;
            reader.reserve::<u32>(block.properties.len(), "state property ordinals")?;
            let ordinal_start =
                u32::try_from(ordinals.len()).map_err(|_| reader.error("state ordinal table exceeds u32"))?;
            for property in &block.properties {
                let value = reader.u32()?;
                if value as usize >= property.values.len() {
                    return Err(reader.error("state property value ordinal out of range"));
                }
                ordinals.push(value);
            }
            let sturdy_mask = reader.u32()?;
            if sturdy_mask & !0x3ffff != 0 {
                return Err(reader.error("sturdy mask uses reserved bits"));
            }
            states.push(BlockState {
                global_id,
                block_index,
                flags,
                fluid_level,
                sturdy_mask,
                fluid,
                ordinal_start,
            });
        }
        reader.finish("FBLK")?;
        Self::finish(blocks, states, ordinals, fluids, reader.budget)
    }

    /// Writes canonical `FBLK` bytes using the image's shared string table.
    pub fn encode(&self, strings: &StringTable) -> Result<Vec<u8>, IrError> {
        validate_blocks(self)?;
        let mut writer = Writer::default();
        writer.count(self.blocks.len(), "block count", MAX_BLOCKS)?;
        for block in &self.blocks {
            writer.u32(block.registry_id);
            writer.string(strings, &block.name)?;
            writer.string(strings, &block.class_name)?;
            writer.count(block.properties.len(), "property count", MAX_PROPERTIES)?;
            for property in &block.properties {
                writer.string(strings, &property.name)?;
                writer.count(property.values.len(), "property value count", MAX_VALUES_PER_PROPERTY)?;
                for value in &property.values {
                    writer.string(strings, value)?;
                }
            }
        }
        writer.count(self.states.len(), "state count", MAX_STATES)?;
        for state in &self.states {
            writer.u32(state.global_id);
            writer.u32(state.block_index);
            writer.u64(state.flags);
            let fluid_kind = self.fluid_kind(state).map_or(Ok(u32::MAX), |value| {
                strings
                    .index_of(value)
                    .ok_or_else(|| IrError::at(writer.bytes.len(), "fluid kind missing from STRS"))
            })?;
            writer.u32(fluid_kind);
            writer.u8(state.fluid_level);
            for &value in self.property_values(state) {
                writer.u32(value);
            }
            writer.u32(state.sturdy_mask);
        }
        Ok(writer.bytes)
    }

    /// Registry name of the state's fluid (`None` for a state without fluid).
    pub fn fluid_kind(&self, state: &BlockState) -> Option<&str> {
        self.fluids.get(state.fluid as usize).map(String::as_str)
    }

    /// Property value ordinals of a state, in its block's property order.
    pub fn property_values(&self, state: &BlockState) -> &[u32] {
        let count = self.blocks[state.block_index as usize].properties.len();
        let start = state.ordinal_start as usize;
        &self.ordinals[start..start + count]
    }

    /// The state with the given global id (`global_id` is usually the row index; binary search otherwise).
    pub fn state(&self, global_id: u32) -> Option<&BlockState> {
        if let Some(state) = self.states.get(global_id as usize) {
            if state.global_id == global_id {
                return Some(state);
            }
        }
        self.states
            .binary_search_by_key(&global_id, |state| state.global_id)
            .ok()
            .map(|index| &self.states[index])
    }

    /// Index into `blocks` of the block with this registry name.
    pub fn block_index(&self, name: &str) -> Option<usize> {
        self.by_name
            .binary_search_by(|&index| self.blocks[index as usize].name.as_bytes().cmp(name.as_bytes()))
            .ok()
            .map(|position| self.by_name[position] as usize)
    }

    /// Global id of the state of `block_index` whose properties are `properties`: `(name, value name)` pairs in
    /// any order, every property of the block exactly once (`None` otherwise).
    pub fn state_id(&self, block_index: usize, properties: &[(&str, &str)]) -> Option<u32> {
        let block = self.blocks.get(block_index)?;
        if properties.len() != block.properties.len() {
            return None;
        }
        let mut ordinal = 0usize;
        for property in &block.properties {
            let (_, value_name) = properties.iter().find(|(name, _)| *name == property.name)?;
            let value = property.values.iter().position(|candidate| candidate == value_name)?;
            ordinal = ordinal * property.values.len() + value;
        }
        self.state_id_at(block_index, ordinal)
    }

    fn state_id_at(&self, block_index: usize, ordinal: usize) -> Option<u32> {
        let base = *self.state_id_base.get(block_index)? as usize;
        let end = self
            .state_id_base
            .get(block_index + 1)
            .map_or(self.state_ids.len(), |&next| next as usize);
        if base + ordinal >= end {
            return None;
        }
        self.state_ids.get(base + ordinal).copied()
    }

    /// Returns the global state id obtained by replacing one property value.
    pub fn set_value(&self, state_index: usize, property_name: &str, value_name: &str) -> Option<u32> {
        let state = self.states.get(state_index)?;
        let block = self.blocks.get(state.block_index as usize)?;
        let property_index = block
            .properties
            .iter()
            .position(|property| property.name == property_name)?;
        let value_index = block.properties[property_index]
            .values
            .iter()
            .position(|value| value == value_name)? as u32;
        let current = self.property_values(state);
        let mut ordinal = 0usize;
        for (index, property) in block.properties.iter().enumerate() {
            let selected = if index == property_index {
                value_index
            } else {
                *current.get(index)?
            };
            ordinal = ordinal
                .checked_mul(property.values.len())?
                .checked_add(selected as usize)?;
        }
        self.state_id_at(state.block_index as usize, ordinal)
    }

    /// The state of `target_block` that takes, for every property the two blocks share by name, the value of
    /// `source_state` when the target accepts that value name; all other properties take their first value
    /// (`copy_properties` semantics of a rule-based provider).
    pub fn copy_properties(&self, source_state: usize, target_block: usize) -> Option<u32> {
        let source = self.states.get(source_state)?;
        let source_block = self.blocks.get(source.block_index as usize)?;
        let target = self.blocks.get(target_block)?;
        let values = self.property_values(source);
        let mut ordinal = 0usize;
        for property in &target.properties {
            let mut chosen = 0usize;
            if let Some(position) = source_block
                .properties
                .iter()
                .position(|candidate| candidate.name == property.name)
            {
                let name = &source_block.properties[position].values[*values.get(position)? as usize];
                if let Some(found) = property.values.iter().position(|candidate| candidate == name) {
                    chosen = found;
                }
            }
            ordinal = ordinal.checked_mul(property.values.len())?.checked_add(chosen)?;
        }
        self.state_id_at(target_block, ordinal)
    }

    fn build_state_id_table(&mut self, budget: &mut DecodeBudget) -> Result<(), IrError> {
        budget.charge_items::<u32>(self.blocks.len() + 1, "state id table bases")?;
        let mut bases = Vec::with_capacity(self.blocks.len());
        let mut total = 0usize;
        for block in &self.blocks {
            let mut combinations = 1usize;
            for property in &block.properties {
                combinations = combinations
                    .checked_mul(property.values.len())
                    .filter(|&count| count <= MAX_STATES)
                    .ok_or_else(|| IrError::at(0, "block property product exceeds state limit"))?;
            }
            bases.push(u32::try_from(total).map_err(|_| IrError::at(0, "state id table exceeds u32"))?);
            total = total
                .checked_add(combinations)
                .filter(|&sum| sum <= MAX_STATES)
                .ok_or_else(|| IrError::at(0, "block property products exceed the state limit"))?;
        }
        if total != self.states.len() {
            return Err(IrError::at(0, "block state combinations are incomplete"));
        }
        budget.charge_items::<u32>(total, "state id lookup table")?;
        let mut ids = vec![u32::MAX; total];
        for state in &self.states {
            let block = &self.blocks[state.block_index as usize];
            let ordinal = property_ordinal(block, self.property_values(state))
                .ok_or_else(|| IrError::at(0, "invalid state property ordinal"))? as usize;
            let slot = ids
                .get_mut(bases[state.block_index as usize] as usize + ordinal)
                .ok_or_else(|| IrError::at(0, "state property ordinal exceeds product"))?;
            if *slot != u32::MAX {
                return Err(IrError::at(0, "duplicate state property combination"));
            }
            *slot = state.global_id;
        }
        if ids.contains(&u32::MAX) {
            return Err(IrError::at(0, "block state combinations are incomplete"));
        }
        self.state_id_base = bases;
        self.state_ids = ids;
        Ok(())
    }
}

fn property_ordinal(block: &Block, values: &[u32]) -> Option<u64> {
    if values.len() != block.properties.len() {
        return None;
    }
    let mut ordinal = 0u64;
    for (property, &value) in block.properties.iter().zip(values) {
        if value as usize >= property.values.len() {
            return None;
        }
        ordinal = ordinal
            .checked_mul(property.values.len() as u64)?
            .checked_add(value as u64)?;
    }
    Some(ordinal)
}

fn validate_blocks(blocks: &BlockTable) -> Result<(), IrError> {
    if blocks.blocks.len() > MAX_BLOCKS || blocks.states.len() > MAX_STATES {
        return Err(IrError::at(0, "block or state count exceeds 65535"));
    }
    let mut previous_id = None;
    for block in &blocks.blocks {
        if previous_id.is_some_and(|previous| previous >= block.registry_id) {
            return Err(IrError::at(0, "blocks are not strictly registry-id sorted"));
        }
        previous_id = Some(block.registry_id);
        for property in &block.properties {
            if property.values.is_empty() {
                return Err(IrError::at(0, "property has no values"));
            }
        }
    }
    let mut previous_state = None;
    for state in &blocks.states {
        if previous_state.is_some_and(|previous| previous >= state.global_id) {
            return Err(IrError::at(0, "global state ids are not strictly ascending"));
        }
        previous_state = Some(state.global_id);
        let block = blocks
            .blocks
            .get(state.block_index as usize)
            .ok_or_else(|| IrError::at(0, "state block index out of range"))?;
        let start = state.ordinal_start as usize;
        let values = blocks
            .ordinals
            .get(start..start + block.properties.len())
            .ok_or_else(|| IrError::at(0, "invalid block state property values or sturdy mask"))?;
        if property_ordinal(block, values).is_none()
            || state.sturdy_mask & !0x3ffff != 0
            || (state.fluid != NO_FLUID && blocks.fluids.get(state.fluid as usize).is_none())
        {
            return Err(IrError::at(0, "invalid block state property values or sturdy mask"));
        }
    }
    Ok(())
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    budget: &'a mut DecodeBudget,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], budget: &'a mut DecodeBudget) -> Self {
        Self {
            bytes,
            offset: 0,
            budget,
        }
    }
    fn take(&mut self, length: usize) -> Result<&'a [u8], IrError> {
        let end = self
            .offset
            .checked_add(length)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| self.error("truncated FBLK section"))?;
        let value = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, IrError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, IrError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, IrError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn count(&mut self, minimum_bytes: usize, what: &str, maximum: usize) -> Result<usize, IrError> {
        let count = self.u32()? as usize;
        if count > maximum || count.saturating_mul(minimum_bytes.max(1)) > self.remaining() {
            return Err(self.error(&format!("{what} exceeds section bounds")));
        }
        Ok(count)
    }
    fn string(&mut self, strings: &StringTable, what: &str) -> Result<String, IrError> {
        let index = self.u32()?;
        let value = strings
            .get(index)
            .ok_or_else(|| self.error(&format!("{what} STR index out of range")))?;
        self.budget.charge(value.len(), what)?;
        Ok(value.to_owned())
    }
    fn reserve<T>(&mut self, count: usize, what: &str) -> Result<(), IrError> {
        self.budget.charge_items::<T>(count, what)
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.offset
    }
    fn finish(&self, what: &str) -> Result<(), IrError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(self.error(&format!("trailing bytes in {what}")))
        }
    }
    fn error(&self, message: &str) -> IrError {
        IrError::at(self.offset, message)
    }
}

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn count(&mut self, value: usize, what: &str, maximum: usize) -> Result<(), IrError> {
        if value > maximum {
            return Err(IrError::at(self.bytes.len(), format!("{what} exceeds limit")));
        }
        self.u32(value as u32);
        Ok(())
    }
    fn string(&mut self, strings: &StringTable, value: &str) -> Result<(), IrError> {
        let index = strings
            .index_of(value)
            .ok_or_else(|| IrError::at(self.bytes.len(), "string missing from STRS"))?;
        self.u32(index);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings() -> StringTable {
        StringTable::new(
            ["minecraft:air", "AirBlock", "axis", "x", "y", "z"]
                .into_iter()
                .map(str::to_owned),
        )
    }

    #[test]
    fn property_domain_and_state_ordinals_round_trip() {
        let strings = strings();
        let table = BlockTable::new(
            vec![Block {
                registry_id: 0,
                name: "minecraft:air".into(),
                class_name: "AirBlock".into(),
                properties: vec![Property {
                    name: "axis".into(),
                    values: vec!["x".into(), "y".into(), "z".into()],
                }],
            }],
            vec![0, 1, 2]
                .into_iter()
                .map(|value| StateRow {
                    global_id: value,
                    block_index: 0,
                    flags: state_flags::AIR,
                    fluid_kind: None,
                    fluid_level: 0,
                    property_values: vec![value],
                    sturdy_mask: 0,
                })
                .collect(),
        )
        .unwrap();
        let encoded = table.encode(&strings).unwrap();
        let decoded = BlockTable::decode(&encoded, &strings).unwrap();
        assert_eq!(decoded, table);
        assert_eq!(decoded.set_value(0, "axis", "z"), Some(2));

        let mut tiny_budget = DecodeBudget::new(1);
        assert!(BlockTable::decode_with_budget(&encoded, &strings, &mut tiny_budget).is_err());
    }
}
