//! Canonical, bounded value tree used by the FEATURES IR and by Java's
//! `FeatureValueCodec263`.
//!
//! `STRS` stores a unique string table sorted by UTF-8 byte order. A value is
//! one tag byte followed by its payload: `0 NULL`, `1 FALSE`, `2 TRUE`,
//! `3 I32`, `4 I64`, `5 F32`, `6 F64`, `7 STR (u32 string index)`,
//! `8 LIST (u32 count, values...)`, or `9 MAP (u32 count, (u32 key index,
//! value)...)`. Map keys are strictly ascending by UTF-8 bytes. Numeric
//! variants are never coerced. The standalone `GVAL` fixture has a 4-byte
//! magic, `u16` version 1, `u16` reserved zero, `STRS`, then one value.
//!
//! Both the complete image and each string/list/map are bounded before an
//! allocation. Value nesting is limited to 64 levels; decoding malformed
//! bytes returns an error rather than panicking.

use core::fmt;

use super::blocks::DecodeBudget;

pub const MAX_VALUE_DEPTH: usize = 64;
pub const MAX_VALUE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_VALUE_ITEMS: usize = 1 << 20;
const GVAL_MAGIC: u32 = u32::from_le_bytes(*b"GVAL");
const GVAL_VERSION: u16 = 1;

/// An owned, typed node in the canonical feature value tree.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    Str(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::I32(a), Self::I32(b)) => a == b,
            (Self::I64(a), Self::I64(b)) => a == b,
            (Self::F32(a), Self::F32(b)) => a.to_bits() == b.to_bits(),
            (Self::F64(a), Self::F64(b)) => a.to_bits() == b.to_bits(),
            (Self::Str(a), Self::Str(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Map(a), Self::Map(b)) => a == b,
            _ => false,
        }
    }
}

/// Unique string values in canonical UTF-8 byte order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StringTable {
    values: Vec<String>,
}

/// A positioned format error. The message names the violated field or limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueError {
    pub message: String,
    pub offset: usize,
}

impl ValueError {
    fn at(offset: usize, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            offset,
        }
    }
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for ValueError {}

impl StringTable {
    /// Creates the canonical table from arbitrary strings.
    pub fn new(values: impl IntoIterator<Item = String>) -> Self {
        let mut values: Vec<String> = values.into_iter().collect();
        values.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        values.dedup_by(|a, b| a.as_bytes() == b.as_bytes());
        Self { values }
    }

    /// Collects every value string and map key into a canonical table.
    pub fn for_value(value: &Value) -> Result<Self, ValueError> {
        let mut values = Vec::new();
        collect_strings(value, 0, &mut values)?;
        Ok(Self::new(values))
    }

    pub fn values(&self) -> &[String] {
        &self.values
    }

    pub fn get(&self, index: u32) -> Option<&str> {
        self.values.get(index as usize).map(String::as_str)
    }

    pub fn index_of(&self, value: &str) -> Option<u32> {
        self.values
            .binary_search_by(|item| item.as_bytes().cmp(value.as_bytes()))
            .ok()
            .and_then(|index| u32::try_from(index).ok())
    }

    /// Encodes the `STRS` section body (count, then length-prefixed UTF-8).
    pub fn encode_section(&self) -> Result<Vec<u8>, ValueError> {
        validate_strings(&self.values)?;
        let mut out = Writer::default();
        out.count(self.values.len())?;
        for value in &self.values {
            out.bytes(value.as_bytes())?;
        }
        Ok(out.buf)
    }

    /// Decodes a `STRS` section body and rejects non-canonical ordering.
    pub fn decode_section(bytes: &[u8]) -> Result<Self, ValueError> {
        let mut budget = DecodeBudget::default();
        Self::decode_section_with_budget(bytes, &mut budget)
    }

    /// Decodes `STRS` while charging owned strings to the full-image budget.
    pub fn decode_section_with_budget(bytes: &[u8], budget: &mut DecodeBudget) -> Result<Self, ValueError> {
        let remaining = budget.limit().saturating_sub(budget.used());
        let mut reader = Reader::with_limit(bytes, remaining);
        let count = reader.count(4, "string count")?;
        let array_bytes = count
            .checked_mul(core::mem::size_of::<String>())
            .ok_or_else(|| ValueError::at(reader.offset, "STRS allocation size overflow"))?;
        reader.charge_array::<String>(count)?;
        budget
            .charge_items::<String>(count, "STRS string table")
            .map_err(|error| ValueError::at(error.offset, error.message))?;
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(reader.string()?);
        }
        reader.finish("STRS")?;
        validate_strings(&values)?;
        budget
            .charge(reader.allocated.saturating_sub(array_bytes), "STRS string contents")
            .map_err(|error| ValueError::at(error.offset, error.message))?;
        Ok(Self { values })
    }
}

impl Value {
    /// Encodes this value using `strings` for every string and map key.
    pub fn encode(&self, strings: &StringTable) -> Result<Vec<u8>, ValueError> {
        let mut writer = Writer::default();
        encode_value(self, strings, 0, &mut writer)?;
        Ok(writer.buf)
    }

    /// Decodes one value, requiring the entire input to be consumed.
    pub fn decode(bytes: &[u8], strings: &StringTable) -> Result<Self, ValueError> {
        if bytes.len() > MAX_VALUE_BYTES {
            return Err(ValueError::at(0, "value exceeds byte limit"));
        }
        let mut reader = Reader::new(bytes);
        let value = decode_value(&mut reader, strings, 0)?;
        reader.finish("value")?;
        Ok(value)
    }

    /// Decodes one value prefix and returns the number of bytes it consumed.
    pub fn decode_prefix(bytes: &[u8], strings: &StringTable) -> Result<(Self, usize), ValueError> {
        let (value, consumed, _) = Self::decode_prefix_with_limit(bytes, strings, MAX_VALUE_BYTES)?;
        Ok((value, consumed))
    }

    /// Decodes a prefix while limiting newly allocated tree storage to the
    /// caller's remaining cumulative budget. Returns the charged byte count.
    pub fn decode_prefix_with_limit(
        bytes: &[u8],
        strings: &StringTable,
        allocation_limit: usize,
    ) -> Result<(Self, usize, usize), ValueError> {
        if bytes.len() > MAX_VALUE_BYTES {
            return Err(ValueError::at(0, "value exceeds byte limit"));
        }
        let mut reader = Reader::with_limit(bytes, allocation_limit.min(MAX_VALUE_BYTES));
        let value = decode_value(&mut reader, strings, 0)?;
        Ok((value, reader.offset, reader.allocated))
    }

    /// Encodes a standalone `GVAL` fixture.
    pub fn encode_gval(&self) -> Result<Vec<u8>, ValueError> {
        let strings = StringTable::for_value(self)?;
        let string_bytes = strings.encode_section()?;
        let value_bytes = self.encode(&strings)?;
        let size = 8usize
            .checked_add(string_bytes.len())
            .and_then(|n| n.checked_add(value_bytes.len()))
            .ok_or_else(|| ValueError::at(0, "GVAL size overflow"))?;
        if size > MAX_VALUE_BYTES {
            return Err(ValueError::at(0, "GVAL exceeds byte limit"));
        }
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&GVAL_MAGIC.to_le_bytes());
        out.extend_from_slice(&GVAL_VERSION.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&string_bytes);
        out.extend_from_slice(&value_bytes);
        Ok(out)
    }

    /// Decodes a standalone `GVAL` fixture.
    pub fn decode_gval(bytes: &[u8]) -> Result<Self, ValueError> {
        if bytes.len() > MAX_VALUE_BYTES {
            return Err(ValueError::at(0, "GVAL exceeds byte limit"));
        }
        let mut reader = Reader::new(bytes);
        if reader.u32()? != GVAL_MAGIC {
            return Err(reader.error("bad GVAL magic"));
        }
        if reader.u16()? != GVAL_VERSION {
            return Err(reader.error("unsupported GVAL version"));
        }
        if reader.u16()? != 0 {
            return Err(reader.error("nonzero GVAL reserved field"));
        }
        let count = reader.count(4, "string count")?;
        reader.charge_array::<String>(count)?;
        let mut strings = Vec::with_capacity(count);
        for _ in 0..count {
            strings.push(reader.string()?);
        }
        validate_strings(&strings)?;
        decode_value(&mut reader, &StringTable { values: strings }, 0).and_then(|value| {
            reader.finish("GVAL")?;
            Ok(value)
        })
    }
}

fn collect_strings(value: &Value, depth: usize, out: &mut Vec<String>) -> Result<(), ValueError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(ValueError::at(0, "value nesting exceeds limit"));
    }
    match value {
        Value::Str(value) => out.push(value.clone()),
        Value::List(values) => {
            check_count(values.len(), "list length")?;
            for value in values {
                collect_strings(value, depth + 1, out)?;
            }
        }
        Value::Map(entries) => {
            check_count(entries.len(), "map length")?;
            let mut previous: Option<&[u8]> = None;
            for (key, value) in entries {
                if let Some(before) = previous {
                    if before >= key.as_bytes() {
                        return Err(ValueError::at(0, "map keys are not strictly UTF-8 sorted"));
                    }
                }
                previous = Some(key.as_bytes());
                out.push(key.clone());
                collect_strings(value, depth + 1, out)?;
            }
        }
        Value::Null | Value::Bool(_) | Value::I32(_) | Value::I64(_) | Value::F32(_) | Value::F64(_) => {}
    }
    Ok(())
}

fn validate_strings(values: &[String]) -> Result<(), ValueError> {
    check_count(values.len(), "string count")?;
    for (index, value) in values.iter().enumerate() {
        if value.len() > MAX_VALUE_BYTES {
            return Err(ValueError::at(0, "string exceeds byte limit"));
        }
        if index > 0 && values[index - 1].as_bytes() >= value.as_bytes() {
            return Err(ValueError::at(0, "string table is not strictly UTF-8 sorted"));
        }
    }
    Ok(())
}

fn encode_value(value: &Value, strings: &StringTable, depth: usize, out: &mut Writer) -> Result<(), ValueError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(ValueError::at(out.buf.len(), "value nesting exceeds limit"));
    }
    match value {
        Value::Null => out.u8(0),
        Value::Bool(false) => out.u8(1),
        Value::Bool(true) => out.u8(2),
        Value::I32(v) => {
            out.u8(3);
            out.i32(*v);
        }
        Value::I64(v) => {
            out.u8(4);
            out.i64(*v);
        }
        Value::F32(v) => {
            out.u8(5);
            out.u32(v.to_bits());
        }
        Value::F64(v) => {
            out.u8(6);
            out.u64(v.to_bits());
        }
        Value::Str(value) => {
            out.u8(7);
            out.u32(
                strings
                    .index_of(value)
                    .ok_or_else(|| ValueError::at(out.buf.len(), "string missing from STRS"))?,
            );
        }
        Value::List(values) => {
            check_count(values.len(), "list length")?;
            out.u8(8);
            out.count(values.len())?;
            for value in values {
                encode_value(value, strings, depth + 1, out)?;
            }
        }
        Value::Map(entries) => {
            check_count(entries.len(), "map length")?;
            out.u8(9);
            out.count(entries.len())?;
            let mut previous: Option<&[u8]> = None;
            for (key, value) in entries {
                if previous.is_some_and(|before| before >= key.as_bytes()) {
                    return Err(ValueError::at(out.buf.len(), "map keys are not strictly UTF-8 sorted"));
                }
                previous = Some(key.as_bytes());
                let key_index = strings
                    .index_of(key)
                    .ok_or_else(|| ValueError::at(out.buf.len(), "map key missing from STRS"))?;
                out.u32(key_index);
                encode_value(value, strings, depth + 1, out)?;
            }
        }
    }
    if out.buf.len() > MAX_VALUE_BYTES {
        return Err(ValueError::at(out.buf.len(), "encoded value exceeds byte limit"));
    }
    Ok(())
}

fn decode_value(reader: &mut Reader<'_>, strings: &StringTable, depth: usize) -> Result<Value, ValueError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(reader.error("value nesting exceeds limit"));
    }
    let tag = reader.u8()?;
    match tag {
        0 => Ok(Value::Null),
        1 => Ok(Value::Bool(false)),
        2 => Ok(Value::Bool(true)),
        3 => Ok(Value::I32(reader.i32()?)),
        4 => Ok(Value::I64(reader.i64()?)),
        5 => Ok(Value::F32(f32::from_bits(reader.u32()?))),
        6 => Ok(Value::F64(f64::from_bits(reader.u64()?))),
        7 => {
            let index = reader.u32()?;
            let value = strings
                .get(index)
                .ok_or_else(|| reader.error("STR index out of range"))?;
            reader.charge(value.len().saturating_add(core::mem::size_of::<String>()))?;
            Ok(Value::Str(value.to_owned()))
        }
        8 => {
            let count = reader.count(1, "list length")?;
            reader.charge_array::<Value>(count)?;
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(decode_value(reader, strings, depth + 1)?);
            }
            Ok(Value::List(values))
        }
        9 => {
            let count = reader.count(5, "map length")?;
            reader.charge_array::<(String, Value)>(count)?;
            let mut entries = Vec::with_capacity(count);
            let mut previous: Option<String> = None;
            for _ in 0..count {
                let index = reader.u32()?;
                let key = strings
                    .get(index)
                    .ok_or_else(|| reader.error("map key STR index out of range"))?
                    .to_owned();
                reader.charge(key.len().saturating_add(core::mem::size_of::<String>()))?;
                if previous
                    .as_ref()
                    .is_some_and(|before| before.as_bytes() >= key.as_bytes())
                {
                    return Err(reader.error("map keys are not strictly UTF-8 sorted"));
                }
                previous = Some(key.clone());
                entries.push((key, decode_value(reader, strings, depth + 1)?));
            }
            Ok(Value::Map(entries))
        }
        _ => Err(reader.error("unknown value tag")),
    }
}

fn check_count(count: usize, what: &str) -> Result<(), ValueError> {
    if count > MAX_VALUE_ITEMS || count > u32::MAX as usize {
        return Err(ValueError::at(0, format!("{what} exceeds item limit")));
    }
    Ok(())
}

#[derive(Default)]
struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn u8(&mut self, value: u8) {
        self.buf.push(value);
    }
    fn u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    fn i32(&mut self, value: i32) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    fn i64(&mut self, value: i64) {
        self.buf.extend_from_slice(&value.to_le_bytes());
    }
    fn count(&mut self, count: usize) -> Result<(), ValueError> {
        check_count(count, "count")?;
        self.u32(count as u32);
        Ok(())
    }
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), ValueError> {
        if bytes.len() > MAX_VALUE_BYTES {
            return Err(ValueError::at(self.buf.len(), "byte string exceeds limit"));
        }
        self.count(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    allocated: usize,
    allocation_limit: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            offset: 0,
            allocated: 0,
            allocation_limit: MAX_VALUE_BYTES,
        }
    }
    fn with_limit(bytes: &'a [u8], allocation_limit: usize) -> Self {
        Self {
            bytes,
            offset: 0,
            allocated: 0,
            allocation_limit,
        }
    }
    fn take(&mut self, len: usize) -> Result<&'a [u8], ValueError> {
        let end = self
            .offset
            .checked_add(len)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| self.error("truncated input"))?;
        let value = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, ValueError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ValueError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, ValueError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, ValueError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i64(&mut self) -> Result<i64, ValueError> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn u64(&mut self) -> Result<u64, ValueError> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    }
    fn count(&mut self, minimum_bytes: usize, what: &str) -> Result<usize, ValueError> {
        let count = self.u32()? as usize;
        if count > MAX_VALUE_ITEMS || count.saturating_mul(minimum_bytes.max(1)) > self.remaining() {
            return Err(self.error(&format!("{what} exceeds input bounds")));
        }
        Ok(count)
    }
    fn charge(&mut self, bytes: usize) -> Result<(), ValueError> {
        self.allocated = self
            .allocated
            .checked_add(bytes)
            .filter(|&total| total <= self.allocation_limit)
            .ok_or_else(|| self.error("decoded allocations exceed byte limit"))?;
        Ok(())
    }
    fn charge_array<T>(&mut self, count: usize) -> Result<(), ValueError> {
        self.charge(
            count
                .checked_mul(core::mem::size_of::<T>())
                .ok_or_else(|| self.error("decoded allocation size overflow"))?,
        )
    }
    fn string(&mut self) -> Result<String, ValueError> {
        let length = self.count(1, "string byte length")?;
        let bytes = self.take(length)?;
        core::str::from_utf8(bytes).map_err(|_| self.error("string is not UTF-8"))?;
        self.charge(length)?;
        Ok(core::str::from_utf8(bytes)
            .map_err(|_| self.error("string is not UTF-8"))?
            .to_owned())
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.offset
    }
    fn finish(&self, what: &str) -> Result<(), ValueError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(self.error(&format!("trailing bytes in {what}")))
        }
    }
    fn error(&self, message: &str) -> ValueError {
        ValueError::at(self.offset, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        Value::Map(vec![
            ("float".into(), Value::F32(0.25)),
            ("list".into(), Value::List(vec![Value::I32(-7), Value::Bool(true)])),
            ("null".into(), Value::Null),
            ("wide".into(), Value::F64(0.25)),
        ])
    }

    #[test]
    fn gval_round_trip_preserves_number_types_and_canonical_bytes() {
        let value = sample();
        let bytes = value.encode_gval().unwrap();
        assert_eq!(Value::decode_gval(&bytes).unwrap(), value);
        assert_eq!(
            Value::decode_gval(&Value::decode_gval(&bytes).unwrap().encode_gval().unwrap()).unwrap(),
            value
        );
    }

    #[test]
    fn rejects_unsorted_map_and_string_table() {
        let value = Value::Map(vec![("z".into(), Value::Null), ("a".into(), Value::Null)]);
        assert!(value.encode_gval().is_err());
        let mut strs = Writer::default();
        strs.u32(2);
        strs.bytes(b"z").unwrap();
        strs.bytes(b"a").unwrap();
        assert!(StringTable::decode_section(&strs.buf).is_err());
    }

    #[test]
    fn malformed_values_return_errors_without_panicking() {
        let value = sample();
        let bytes = value.encode_gval().unwrap();
        for end in 0..bytes.len() {
            assert!(Value::decode_gval(&bytes[..end]).is_err());
        }
        let mut bad_tag = Value::Null.encode_gval().unwrap();
        let value_tag = bad_tag.len() - 1;
        bad_tag[value_tag] = 255;
        assert!(Value::decode_gval(&bad_tag).is_err());
    }
}
