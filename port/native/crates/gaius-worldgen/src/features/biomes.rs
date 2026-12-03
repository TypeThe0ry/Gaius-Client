//! Generator feature order (`FSEQ`) and biome-to-sequence mapping (`FBIO`).

use super::blocks::DecodeBudget;
use super::ir::IrError;
use super::value::StringTable;
use std::collections::BTreeSet;

pub const MAX_STEPS: usize = 64;
pub const MAX_BIOMES: usize = 65_535;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FeatureSequence {
    /// A slot is `None` for an empty `FeatureSorter` slot and `Some(program_id)` otherwise.
    pub steps: Vec<Vec<Option<u32>>>,
}

impl FeatureSequence {
    pub fn decode(bytes: &[u8]) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        Self::decode_with_budget(bytes, &mut budget)
    }

    pub fn decode_with_budget(bytes: &[u8], budget: &mut DecodeBudget) -> Result<Self, IrError> {
        let mut reader = Reader::new(bytes, budget);
        let count = reader.count(4, "step count", MAX_STEPS)?;
        reader.reserve::<Vec<Option<u32>>>(count, "feature sequence step rows")?;
        let mut steps = Vec::with_capacity(count);
        for step_index in 0..count {
            let slots = reader.count(4, "step slot count", u32::MAX as usize)?;
            reader.reserve::<Option<u32>>(slots, "feature sequence slots")?;
            let mut step = Vec::with_capacity(slots);
            for _ in 0..slots {
                let index = reader.u32()?;
                if step_index < 6 && index != u32::MAX {
                    return Err(reader.error("prefix FSEQ slot must be NONE"));
                }
                step.push((index != u32::MAX).then_some(index));
            }
            steps.push(step);
        }
        reader.finish("FSEQ")?;
        Ok(Self { steps })
    }

    pub fn encode(&self, program_count: usize) -> Result<Vec<u8>, IrError> {
        if self.steps.len() > MAX_STEPS {
            return Err(IrError::at(0, "FSEQ has too many steps"));
        }
        let mut writer = Writer::default();
        writer.count(self.steps.len(), "step count", MAX_STEPS)?;
        for (step_index, step) in self.steps.iter().enumerate() {
            writer.count(step.len(), "step slot count", u32::MAX as usize)?;
            for &index in step {
                match index {
                    None => writer.u32(u32::MAX),
                    Some(_) if step_index < 6 => {
                        return Err(IrError::at(writer.bytes.len(), "prefix FSEQ slot must be NONE"));
                    }
                    Some(index) if index as usize >= program_count => {
                        return Err(IrError::at(writer.bytes.len(), "FSEQ program index out of range"));
                    }
                    Some(index) => writer.u32(index),
                }
            }
        }
        Ok(writer.bytes)
    }

    pub fn validate_program_kinds(&self, kinds: &[u8]) -> Result<(), IrError> {
        for (step_index, step) in self.steps.iter().enumerate().skip(6) {
            for &index in step.iter().flatten() {
                if kinds.get(index as usize) != Some(&0) {
                    return Err(IrError::at(
                        0,
                        format!("FSEQ step {step_index} does not reference a placed program"),
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Biome {
    pub global_id: u32,
    pub name: String,
    pub has_precipitation: bool,
    pub frozen_temperature_modifier: bool,
    pub temperature: f32,
    pub downfall: f32,
    /// Per-step `FeatureSorter.indexMapping` entries into [`FeatureSequence`].
    pub step_indices: Vec<Vec<u32>>,
    /// One bit per placed FPRG record, least-significant bit first.
    pub has_feature: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BiomeTable {
    pub biomes: Vec<Biome>,
}

impl BiomeTable {
    pub fn decode(
        bytes: &[u8],
        strings: &StringTable,
        sequence: &FeatureSequence,
        placed_count: usize,
    ) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        Self::decode_with_budget(bytes, strings, sequence, placed_count, &mut budget)
    }

    pub fn decode_with_budget(
        bytes: &[u8],
        strings: &StringTable,
        sequence: &FeatureSequence,
        placed_count: usize,
        budget: &mut DecodeBudget,
    ) -> Result<Self, IrError> {
        let mut reader = Reader::new(bytes, budget);
        let count = reader.count(21, "biome count", MAX_BIOMES)?;
        reader.reserve::<Biome>(count, "biome rows")?;
        let mut biomes = Vec::with_capacity(count);
        for _ in 0..count {
            let global_id = reader.u32()?;
            let name = reader.string(strings, "biome name")?;
            let flags = reader.u8()?;
            if flags & !0x03 != 0 {
                return Err(reader.error("FBIO biome flags use reserved bits"));
            }
            let temperature = reader.f32()?;
            let downfall = reader.f32()?;
            let step_count = reader.count(4, "biome step count", MAX_STEPS)?;
            if step_count != sequence.steps.len() {
                return Err(reader.error("FBIO step count differs from FSEQ"));
            }
            reader.reserve::<Vec<u32>>(step_count, "biome feature step rows")?;
            let mut step_indices = Vec::with_capacity(step_count);
            for (step_index, sequence_step) in sequence.steps.iter().enumerate() {
                let index_count = reader.count(4, "biome step index count", sequence_step.len())?;
                reader.reserve::<u32>(index_count, "biome feature step indices")?;
                let mut indices = Vec::with_capacity(index_count);
                for _ in 0..index_count {
                    let index = reader.u32()?;
                    if index as usize >= sequence_step.len() {
                        return Err(reader.error("FBIO sequence index out of range"));
                    }
                    if step_index >= 6 && sequence_step[index as usize].is_none() {
                        return Err(reader.error("FBIO references an empty FSEQ slot"));
                    }
                    indices.push(index);
                }
                // Keep the vanilla HolderSet stream order. It usually follows
                // the sorter index, but the wire contract must preserve it.
                reader.budget.charge(
                    index_count
                        .checked_mul(64)
                        .ok_or_else(|| reader.error("biome mapping validation size overflow"))?,
                    "biome mapping validation set",
                )?;
                let unique: BTreeSet<u32> = indices.iter().copied().collect();
                if unique.len() != indices.len() {
                    return Err(reader.error("FBIO step mapping contains duplicate sequence indices"));
                }
                step_indices.push(indices);
            }
            let bit_len = reader.count(1, "hasFeature bitset length", placed_count.div_ceil(8))?;
            if bit_len != placed_count.div_ceil(8) {
                return Err(reader.error("FBIO hasFeature bitset has the wrong length"));
            }
            reader.reserve::<u8>(bit_len, "biome hasFeature bitset")?;
            let has_feature = reader.take(bit_len)?.to_vec();
            if placed_count & 7 != 0 && bit_len != 0 {
                let used_bits = placed_count % 8;
                if has_feature[bit_len - 1] & !((1u8 << used_bits) - 1) != 0 {
                    return Err(reader.error("FBIO hasFeature bitset has nonzero padding bits"));
                }
            }
            biomes.push(Biome {
                global_id,
                name,
                has_precipitation: flags & 1 != 0,
                frozen_temperature_modifier: flags & 2 != 0,
                temperature,
                downfall,
                step_indices,
                has_feature,
            });
        }
        if biomes.windows(2).any(|pair| pair[0].global_id >= pair[1].global_id) {
            return Err(reader.error("biomes are not strictly registry-id sorted"));
        }
        reader.finish("FBIO")?;
        Ok(Self { biomes })
    }

    pub fn encode(
        &self,
        strings: &StringTable,
        sequence: &FeatureSequence,
        placed_count: usize,
    ) -> Result<Vec<u8>, IrError> {
        if self.biomes.len() > MAX_BIOMES
            || self
                .biomes
                .windows(2)
                .any(|pair| pair[0].global_id >= pair[1].global_id)
        {
            return Err(IrError::at(0, "biomes are not strictly registry-id sorted"));
        }
        let mut writer = Writer::default();
        writer.count(self.biomes.len(), "biome count", MAX_BIOMES)?;
        for biome in &self.biomes {
            if biome.step_indices.len() != sequence.steps.len() || biome.has_feature.len() != placed_count.div_ceil(8) {
                return Err(IrError::at(
                    writer.bytes.len(),
                    "biome mapping or hasFeature length is invalid",
                ));
            }
            writer.u32(biome.global_id);
            writer.string(strings, &biome.name)?;
            writer.u8((biome.has_precipitation as u8) | ((biome.frozen_temperature_modifier as u8) << 1));
            writer.f32(biome.temperature);
            writer.f32(biome.downfall);
            writer.count(biome.step_indices.len(), "biome step count", MAX_STEPS)?;
            for (step_index, (indices, sequence_step)) in biome.step_indices.iter().zip(&sequence.steps).enumerate() {
                let unique: BTreeSet<u32> = indices.iter().copied().collect();
                if indices.len() > sequence_step.len()
                    || unique.len() != indices.len()
                    || indices.iter().any(|&index| {
                        index as usize >= sequence_step.len()
                            || (step_index >= 6 && sequence_step[index as usize].is_none())
                    })
                {
                    return Err(IrError::at(
                        writer.bytes.len(),
                        "invalid biome feature sequence mapping",
                    ));
                }
                writer.count(indices.len(), "biome step index count", sequence_step.len())?;
                for &index in indices {
                    writer.u32(index);
                }
            }
            if placed_count & 7 != 0 && !biome.has_feature.is_empty() {
                let used_bits = placed_count % 8;
                if biome
                    .has_feature
                    .last()
                    .is_some_and(|last| last & !((1u8 << used_bits) - 1) != 0)
                {
                    return Err(IrError::at(writer.bytes.len(), "hasFeature has nonzero padding bits"));
                }
            }
            writer.count(
                biome.has_feature.len(),
                "hasFeature bitset length",
                placed_count.div_ceil(8),
            )?;
            writer.bytes.extend_from_slice(&biome.has_feature);
        }
        Ok(writer.bytes)
    }

    pub fn has_feature(&self, biome_index: usize, placed_index: usize) -> Option<bool> {
        let biome = self.biomes.get(biome_index)?;
        let byte = *biome.has_feature.get(placed_index / 8)?;
        Some(byte & (1 << (placed_index % 8)) != 0)
    }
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
            .ok_or_else(|| self.error("truncated biome section"))?;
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
    fn f32(&mut self) -> Result<f32, IrError> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn count(&mut self, minimum: usize, what: &str, maximum: usize) -> Result<usize, IrError> {
        let count = self.u32()? as usize;
        if count > maximum || count.saturating_mul(minimum.max(1)) > self.remaining() {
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
    fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }
    fn count(&mut self, count: usize, what: &str, maximum: usize) -> Result<(), IrError> {
        if count > maximum || count > u32::MAX as usize {
            return Err(IrError::at(self.bytes.len(), format!("{what} exceeds limit")));
        }
        self.u32(count as u32);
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

    #[test]
    fn sequence_preserves_empty_prefix_slots_and_index_order() {
        let sequence = FeatureSequence {
            steps: vec![
                vec![None, None],
                vec![None],
                vec![],
                vec![],
                vec![],
                vec![],
                vec![Some(0), Some(1)],
            ],
        };
        let bytes = sequence.encode(2).unwrap();
        assert_eq!(FeatureSequence::decode(&bytes).unwrap(), sequence);
        let mut sequence_budget = DecodeBudget::new(1);
        assert!(FeatureSequence::decode_with_budget(&bytes, &mut sequence_budget).is_err());
        assert!(sequence.validate_program_kinds(&[0, 0]).is_ok());
        let bad_kinds = [1, 0];
        assert!(sequence.validate_program_kinds(&bad_kinds).is_err());
    }

    #[test]
    fn biome_mappings_preserve_prefix_none_slots_and_vanilla_order() {
        let strings = StringTable::new(["minecraft:test".into()]);
        let sequence = FeatureSequence {
            steps: vec![vec![None, None], vec![], vec![], vec![], vec![], vec![], vec![Some(0)]],
        };
        let table = BiomeTable {
            biomes: vec![Biome {
                global_id: 0,
                name: "minecraft:test".into(),
                has_precipitation: false,
                frozen_temperature_modifier: false,
                temperature: 0.5,
                downfall: 0.5,
                step_indices: vec![vec![1, 0], vec![], vec![], vec![], vec![], vec![], vec![0]],
                has_feature: vec![1],
            }],
        };
        let bytes = table.encode(&strings, &sequence, 1).unwrap();
        assert_eq!(BiomeTable::decode(&bytes, &strings, &sequence, 1).unwrap(), table);
        let mut biome_budget = DecodeBudget::new(1);
        assert!(BiomeTable::decode_with_budget(&bytes, &strings, &sequence, 1, &mut biome_budget).is_err());
    }
}
