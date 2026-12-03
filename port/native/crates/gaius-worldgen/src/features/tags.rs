//! Live-bound block tag membership from the `FTAG` section.

use super::blocks::DecodeBudget;
use super::ir::IrError;
use super::value::StringTable;

const MAX_TAGS: usize = 1 << 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockTag {
    pub name: String,
    /// False when the Java registry knew the key but the live tag was unbound.
    pub bound: bool,
    /// Indices into `BlockTable::blocks`, strictly ascending.
    pub block_indices: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagTable {
    pub tags: Vec<BlockTag>,
}

impl TagTable {
    /// Compares every decoded bound tag with a fresh Java-style membership
    /// table `(name, sorted block indices)`, returning the first mismatch.
    pub fn first_membership_mismatch<'a>(
        &'a self,
        expected: &'a [(String, Vec<u32>)],
    ) -> Option<(&'a str, &'static str)> {
        if self.tags.len() != expected.len() {
            return Some(("<count>", "tag count differs"));
        }
        for (actual, (name, members)) in self.tags.iter().zip(expected) {
            if !actual.bound {
                return Some((actual.name.as_str(), "tag is unbound"));
            }
            if actual.name != *name {
                return Some((actual.name.as_str(), "tag name differs"));
            }
            if actual.block_indices != *members {
                return Some((actual.name.as_str(), "tag membership differs"));
            }
        }
        None
    }
    /// Decodes `FTAG`; names and block membership must both be canonical.
    pub fn decode(bytes: &[u8], strings: &StringTable, block_count: usize) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        Self::decode_with_budget(bytes, strings, block_count, &mut budget)
    }

    /// Decodes `FTAG` using a budget shared with the caller's other sections.
    pub fn decode_with_budget(
        bytes: &[u8],
        strings: &StringTable,
        block_count: usize,
        budget: &mut DecodeBudget,
    ) -> Result<Self, IrError> {
        let mut reader = Reader::new(bytes, budget);
        let count = reader.count(8, "tag count", MAX_TAGS)?;
        reader.reserve::<BlockTag>(count, "tag rows")?;
        let mut tags = Vec::with_capacity(count);
        for _ in 0..count {
            let name = reader.string(strings, "tag name")?;
            let members = reader.count(4, "tag membership count", block_count.saturating_add(1))?;
            let unbound = members == 1 && reader.peek_u32()? == u32::MAX;
            if unbound {
                reader.u32()?;
                tags.push(BlockTag {
                    name,
                    bound: false,
                    block_indices: Vec::new(),
                });
                continue;
            }
            if members > block_count {
                return Err(reader.error("tag membership count exceeds block count"));
            }
            reader.reserve::<u32>(members, "tag block members")?;
            let mut block_indices = Vec::with_capacity(members);
            let mut previous = None;
            for _ in 0..members {
                let index = reader.u32()?;
                if index as usize >= block_count {
                    return Err(reader.error("tag block index out of range"));
                }
                if previous.is_some_and(|before| before >= index) {
                    return Err(reader.error("tag block indices are not strictly ascending"));
                }
                previous = Some(index);
                block_indices.push(index);
            }
            tags.push(BlockTag {
                name,
                bound: true,
                block_indices,
            });
        }
        if tags
            .windows(2)
            .any(|pair| pair[0].name.as_bytes() >= pair[1].name.as_bytes())
        {
            return Err(reader.error("tag names are not strictly UTF-8 sorted"));
        }
        reader.finish("FTAG")?;
        Ok(Self { tags })
    }

    pub fn encode(&self, strings: &StringTable, block_count: usize) -> Result<Vec<u8>, IrError> {
        if self.tags.len() > MAX_TAGS
            || self
                .tags
                .windows(2)
                .any(|pair| pair[0].name.as_bytes() >= pair[1].name.as_bytes())
        {
            return Err(IrError::at(0, "tag names are not strictly UTF-8 sorted"));
        }
        let mut writer = Writer::default();
        writer.count(self.tags.len(), "tag count", MAX_TAGS)?;
        for tag in &self.tags {
            writer.string(strings, &tag.name)?;
            if !tag.bound {
                if !tag.block_indices.is_empty() {
                    return Err(IrError::at(writer.bytes.len(), "unbound tag cannot have members"));
                }
                writer.count(1, "unbound tag sentinel", 1)?;
                writer.u32(u32::MAX);
                continue;
            }
            if tag.block_indices.len() > block_count
                || tag.block_indices.windows(2).any(|pair| pair[0] >= pair[1])
                || tag.block_indices.iter().any(|&index| index as usize >= block_count)
            {
                return Err(IrError::at(writer.bytes.len(), "invalid tag block membership"));
            }
            writer.count(tag.block_indices.len(), "tag membership count", block_count)?;
            for &index in &tag.block_indices {
                writer.u32(index);
            }
        }
        Ok(writer.bytes)
    }

    pub fn get(&self, name: &str) -> Option<&BlockTag> {
        self.tags
            .binary_search_by(|tag| tag.name.as_bytes().cmp(name.as_bytes()))
            .ok()
            .map(|index| &self.tags[index])
    }

    pub fn contains(&self, tag_name: &str, block_index: u32) -> Option<bool> {
        let tag = self.get(tag_name)?;
        if !tag.bound {
            return None;
        }
        Some(tag.block_indices.binary_search(&block_index).is_ok())
    }

    pub fn unbound_names(&self) -> impl Iterator<Item = &str> {
        self.tags.iter().filter(|tag| !tag.bound).map(|tag| tag.name.as_str())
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
            .ok_or_else(|| self.error("truncated FTAG section"))?;
        let value = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(value)
    }
    fn u32(&mut self) -> Result<u32, IrError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn peek_u32(&self) -> Result<u32, IrError> {
        let bytes = self
            .bytes
            .get(self.offset..self.offset.saturating_add(4))
            .filter(|bytes| bytes.len() == 4)
            .ok_or_else(|| self.error("truncated FTAG section"))?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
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
    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
    fn count(&mut self, count: usize, what: &str, maximum: usize) -> Result<(), IrError> {
        if count > maximum {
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
    fn membership_round_trip_and_missing_tag_are_distinct() {
        let strings = StringTable::new(["minecraft:leaves".into(), "minecraft:logs".into()]);
        let table = TagTable {
            tags: vec![
                BlockTag {
                    name: "minecraft:leaves".into(),
                    bound: true,
                    block_indices: vec![0, 2],
                },
                BlockTag {
                    name: "minecraft:logs".into(),
                    bound: true,
                    block_indices: vec![1],
                },
            ],
        };
        let bytes = table.encode(&strings, 3).unwrap();
        assert_eq!(TagTable::decode(&bytes, &strings, 3).unwrap(), table);
        let mut budget = DecodeBudget::new(1);
        assert!(TagTable::decode_with_budget(&bytes, &strings, 3, &mut budget).is_err());
        assert_eq!(table.contains("minecraft:leaves", 2), Some(true));
        assert_eq!(table.contains("minecraft:leaves", 1), Some(false));
        assert_eq!(table.contains("minecraft:missing", 1), None);
    }

    #[test]
    fn unbound_tag_sentinel_is_distinct_from_empty_bound_tag() {
        let strings = StringTable::new(["minecraft:empty".into(), "minecraft:missing".into()]);
        let table = TagTable {
            tags: vec![
                BlockTag {
                    name: "minecraft:empty".into(),
                    bound: true,
                    block_indices: vec![],
                },
                BlockTag {
                    name: "minecraft:missing".into(),
                    bound: false,
                    block_indices: vec![],
                },
            ],
        };
        let bytes = table.encode(&strings, 0).unwrap();
        assert_eq!(TagTable::decode(&bytes, &strings, 0).unwrap(), table);
    }

    #[test]
    fn block_and_tag_decoders_share_one_cumulative_budget() {
        use super::super::blocks::{Block, BlockTable, StateRow};

        let strings = StringTable::new(
            ["minecraft:air", "AirBlock", "minecraft:empty"]
                .into_iter()
                .map(str::to_owned),
        );
        let blocks = BlockTable::new(
            vec![Block {
                registry_id: 0,
                name: "minecraft:air".into(),
                class_name: "AirBlock".into(),
                properties: Vec::new(),
            }],
            vec![StateRow {
                global_id: 0,
                block_index: 0,
                flags: 0,
                fluid_kind: None,
                fluid_level: 0,
                property_values: Vec::new(),
                sturdy_mask: 0,
            }],
        )
        .unwrap();
        let blocks_bytes = blocks.encode(&strings).unwrap();
        let tags = TagTable {
            tags: vec![BlockTag {
                name: "minecraft:empty".into(),
                bound: true,
                block_indices: vec![0],
            }],
        };
        let tags_bytes = tags.encode(&strings, 1).unwrap();

        let mut probe = DecodeBudget::new(usize::MAX);
        BlockTable::decode_with_budget(&blocks_bytes, &strings, &mut probe).unwrap();
        let after_blocks = probe.used();
        TagTable::decode_with_budget(&tags_bytes, &strings, 1, &mut probe).unwrap();
        let combined = probe.used();
        assert!(combined > after_blocks);

        let mut constrained = DecodeBudget::new(combined - 1);
        BlockTable::decode_with_budget(&blocks_bytes, &strings, &mut constrained).unwrap();
        assert!(TagTable::decode_with_budget(&tags_bytes, &strings, 1, &mut constrained).is_err());
    }

    #[test]
    fn exact_membership_comparator_reports_equal_and_first_difference() {
        let table = TagTable {
            tags: vec![BlockTag {
                name: "minecraft:leaves".into(),
                bound: true,
                block_indices: vec![0, 2],
            }],
        };
        let expected = vec![("minecraft:leaves".to_owned(), vec![0, 2])];
        assert_eq!(table.first_membership_mismatch(&expected), None);
        let changed = vec![("minecraft:leaves".to_owned(), vec![0, 1])];
        assert_eq!(
            table.first_membership_mismatch(&changed),
            Some(("minecraft:leaves", "tag membership differs"))
        );
    }
}
