//! GFIR container framing and canonical section ordering.
//!
//! The 16-byte header is `GFIR:u32, version:u16, semantics:u8, reserved:u8,
//! section_count:u32, total_len:u32`, all little-endian. Each section is a
//! four-byte ASCII tag interpreted as a little-endian `u32`, a `u32` payload
//! length, and the payload. Unknown tags are skipped. Known section bodies
//! are retained verbatim here and decoded by their owning table modules.
//! Encoding emits all known sections in `STRS,FBLK,FTAG,FBIO,FSEQ,FPRG,FMET`
//! order, making decode/encode stable for canonical images.
//!
//! A GFIR image is limited to 4 MiB. Section counts, section lengths and total
//! lengths are checked before storage is allocated. Duplicate known sections,
//! missing known sections, trailing bytes, unsupported versions and bad
//! reserved fields are errors.

use core::fmt;
use std::collections::BTreeMap;

use super::biomes::{BiomeTable, FeatureSequence};
use super::blocks::{BlockTable, DecodeBudget};
use super::coverage::{BehaviorClass, FeatureMetadata};
use super::program::ProgramTable;
use super::tags::TagTable;
use super::value::{StringTable, ValueError, MAX_VALUE_BYTES};

pub const MAGIC: u32 = u32::from_le_bytes(*b"GFIR");
pub const VERSION: u16 = 1;
/// Profile feature-semantics code implemented by this parser.
pub const FEATURE_SEMANTICS_CODE: u8 = 1;
pub const HEADER_LEN: usize = 16;
pub const SECTION_HEADER_LEN: usize = 8;
pub const MAX_IMAGE_BYTES: usize = MAX_VALUE_BYTES;
pub const CANONICAL_26_3_GFIR_SHA256: &str = "4925c953056aa02e10642d94ed0bd9a6286f0d59d310dcbd304e3c64c45b1117";

#[doc(hidden)]
pub fn assert_canonical_26_3_gfir(bytes: &[u8], source: &str) {
    let digest = super::sha256::digest_zeroed(bytes, 0, 0);
    let mut actual = String::with_capacity(64);
    for byte in digest {
        use core::fmt::Write;
        write!(&mut actual, "{byte:02x}").unwrap();
    }
    assert_eq!(
        actual, CANONICAL_26_3_GFIR_SHA256,
        "non-canonical 26.3 GFIR loaded by {source}"
    );
}

pub const fn tag(name: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*name)
}

pub const TAG_STRINGS: u32 = tag(b"STRS");
pub const TAG_BLOCKS: u32 = tag(b"FBLK");
pub const TAG_TAGS: u32 = tag(b"FTAG");
pub const TAG_BIOMES: u32 = tag(b"FBIO");
pub const TAG_SEQUENCE: u32 = tag(b"FSEQ");
pub const TAG_PROGRAM: u32 = tag(b"FPRG");
/// Wire tag `FMET` names the feature metadata section (`FMETA` in prose).
pub const TAG_METADATA: u32 = tag(b"FMET");

const CANONICAL_TAGS: [u32; 7] = [
    TAG_STRINGS,
    TAG_BLOCKS,
    TAG_TAGS,
    TAG_BIOMES,
    TAG_SEQUENCE,
    TAG_PROGRAM,
    TAG_METADATA,
];

/// A malformed or unsupported GFIR image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrError {
    pub message: String,
    pub offset: usize,
}

impl IrError {
    pub(crate) fn at(offset: usize, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            offset,
        }
    }
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for IrError {}

impl From<ValueError> for IrError {
    fn from(error: ValueError) -> Self {
        Self::at(error.offset, error.message)
    }
}

/// One section payload. Unknown sections are omitted by [`FeatureIr::decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub tag: u32,
    pub bytes: Vec<u8>,
}

impl Section {
    pub fn new(tag: u32, bytes: Vec<u8>) -> Self {
        Self { tag, bytes }
    }
}

/// Canonical GFIR image. Typed block, biome, tag, sequence, and program views
/// are supplied by their respective modules; `sections` is the wire-level
/// representation shared by those decoders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureIr {
    pub semantics: u8,
    sections: BTreeMap<u32, Vec<u8>>,
}

/// Fully decoded, cross-validated feature data. This is the parse-complete
/// input to coverage evaluation and later feature execution; it contains no
/// references to vanilla Java objects.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedFeatureIr {
    pub image: FeatureIr,
    pub strings: StringTable,
    pub blocks: BlockTable,
    pub tags: TagTable,
    pub sequence: FeatureSequence,
    pub biomes: BiomeTable,
    pub programs: ProgramTable,
    /// Closure types: the codec discriminators discovered in the decoded FPRG trees plus the block behaviour
    /// classes that override survival or shape updates and are named by the programs (`TypeKind::Behavior`).
    /// Equal to `metadata.closure_types` (validated at decode time).
    pub reachable_types: Vec<super::coverage::TypeRef>,
    pub metadata: FeatureMetadata,
    /// Schema validation of all program trees (strict fields, lenient type names): typed node counts and the
    /// types that the parse registry does not know. Empty `unsupported` for every vanilla image.
    pub validation: super::program::schema::Validation,
}

impl DecodedFeatureIr {
    /// Behaviour row (`FMET`) of the block class of the state with this global id. For `would_survive` style
    /// checks: a state whose row does not [`override`](BehaviorClass::overrides) survival always survives, and
    /// a block whose class is `closure_relevant` must be in the exec list of the executing package.
    pub fn state_behavior(&self, global_state_id: u32) -> Option<&BehaviorClass> {
        let state = self.blocks.state(global_state_id)?;
        let block = self.blocks.blocks.get(state.block_index as usize)?;
        self.metadata.behavior_of(&block.class_name)
    }
}

impl FeatureIr {
    /// Creates a canonical image from all seven required sections.
    pub fn new(semantics: u8, sections: impl IntoIterator<Item = Section>) -> Result<Self, IrError> {
        if semantics != FEATURE_SEMANTICS_CODE {
            return Err(IrError::at(
                6,
                format!("unsupported feature semantics code {semantics}"),
            ));
        }
        let mut known = BTreeMap::new();
        for section in sections {
            if !CANONICAL_TAGS.contains(&section.tag) {
                return Err(IrError::at(
                    0,
                    format!("unknown section tag {} supplied to encoder", tag_name(section.tag)),
                ));
            }
            if known.insert(section.tag, section.bytes).is_some() {
                return Err(IrError::at(0, format!("duplicate section {}", tag_name(section.tag))));
            }
        }
        for required in CANONICAL_TAGS {
            if !known.contains_key(&required) {
                return Err(IrError::at(0, format!("missing section {}", tag_name(required))));
            }
        }
        Ok(Self {
            semantics,
            sections: known,
        })
    }

    /// Decodes the container and skips unrecognized section tags.
    pub fn decode(bytes: &[u8]) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        let image = Self::decode_container(bytes, &mut budget)?;
        StringTable::decode_section_with_budget(
            image
                .section(TAG_STRINGS)
                .ok_or_else(|| IrError::at(0, "missing STRS"))?,
            &mut budget,
        )?;
        Ok(image)
    }

    fn decode_container(bytes: &[u8], budget: &mut DecodeBudget) -> Result<Self, IrError> {
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(IrError::at(0, "GFIR exceeds image size limit"));
        }
        let mut reader = Reader::new(bytes, budget);
        if reader.u32()? != MAGIC {
            return Err(reader.error("bad GFIR magic"));
        }
        if reader.u16()? != VERSION {
            return Err(reader.error("unsupported GFIR version"));
        }
        let semantics = reader.u8()?;
        if semantics != FEATURE_SEMANTICS_CODE {
            return Err(reader.error(&format!("unsupported feature semantics code {semantics}")));
        }
        if reader.u8()? != 0 {
            return Err(reader.error("nonzero GFIR reserved field"));
        }
        let section_count = reader.u32()? as usize;
        let total_len = reader.u32()? as usize;
        if total_len != bytes.len() {
            return Err(reader.error("GFIR total length does not match input"));
        }
        if section_count > 4096 || section_count.saturating_mul(SECTION_HEADER_LEN) > reader.remaining() {
            return Err(reader.error("GFIR section count exceeds input bounds"));
        }
        reader
            .budget
            .charge_items::<(u32, Vec<u8>)>(section_count, "GFIR section table")?;
        let mut sections = BTreeMap::new();
        for _ in 0..section_count {
            let section_offset = reader.offset;
            let section_tag = reader.u32()?;
            let section_len = reader.u32()? as usize;
            let payload = reader.take(section_len)?;
            if CANONICAL_TAGS.contains(&section_tag) {
                reader.budget.charge(section_len, "GFIR retained section bytes")?;
                if sections.insert(section_tag, payload.to_vec()).is_some() {
                    return Err(IrError::at(
                        section_offset,
                        format!("duplicate section {}", tag_name(section_tag)),
                    ));
                }
            }
        }
        reader.finish()?;
        for required in CANONICAL_TAGS {
            if !sections.contains_key(&required) {
                return Err(IrError::at(
                    HEADER_LEN,
                    format!("missing section {}", tag_name(required)),
                ));
            }
        }
        Ok(Self { semantics, sections })
    }

    /// Decodes all required typed sections, validates cross-section
    /// references, and checks the metadata counts against their source rows.
    pub fn decode_complete(bytes: &[u8]) -> Result<DecodedFeatureIr, IrError> {
        let mut budget = DecodeBudget::default();
        let image = Self::decode_container(bytes, &mut budget)?;
        let strings = StringTable::decode_section_with_budget(
            image
                .section(TAG_STRINGS)
                .ok_or_else(|| IrError::at(0, "missing STRS"))?,
            &mut budget,
        )?;
        let blocks = BlockTable::decode_with_budget(
            image
                .section(TAG_BLOCKS)
                .ok_or_else(|| IrError::at(0, "missing FBLK"))?,
            &strings,
            &mut budget,
        )?;
        let tags = TagTable::decode_with_budget(
            image.section(TAG_TAGS).ok_or_else(|| IrError::at(0, "missing FTAG"))?,
            &strings,
            blocks.blocks.len(),
            &mut budget,
        )?;
        let sequence = FeatureSequence::decode_with_budget(
            image
                .section(TAG_SEQUENCE)
                .ok_or_else(|| IrError::at(0, "missing FSEQ"))?,
            &mut budget,
        )?;
        let programs = ProgramTable::decode_with_budget(
            image
                .section(TAG_PROGRAM)
                .ok_or_else(|| IrError::at(0, "missing FPRG"))?,
            &strings,
            &mut budget,
        )?;
        budget.charge_items::<u8>(programs.nodes.len(), "FSEQ program-kind validation")?;
        sequence.validate_program_kinds(
            &programs
                .nodes
                .iter()
                .map(|program| program.kind.to_wire())
                .collect::<Vec<_>>(),
        )?;
        let biomes = BiomeTable::decode_with_budget(
            image
                .section(TAG_BIOMES)
                .ok_or_else(|| IrError::at(0, "missing FBIO"))?,
            &strings,
            &sequence,
            programs.placed_count(),
            &mut budget,
        )?;
        let metadata = FeatureMetadata::decode_with_budget(
            image
                .section(TAG_METADATA)
                .ok_or_else(|| IrError::at(0, "missing FMET"))?,
            &strings,
            &mut budget,
        )?;
        if metadata.from_step != 6
            || metadata.placed_count as usize != programs.placed_count()
            || metadata.configured_count as usize != programs.nodes.len() - programs.placed_count()
            || metadata.biome_count as usize != biomes.biomes.len()
            || metadata.state_count as usize != blocks.states.len()
            || metadata.tag_count as usize != tags.tags.len()
        {
            return Err(IrError::at(0, "FMET counts disagree with decoded sections"));
        }
        let mut reachable_types = programs.reachable_types(&mut budget)?;
        reachable_types.extend(metadata.behavior_types());
        reachable_types.sort();
        if reachable_types != metadata.closure_types {
            return Err(IrError::at(
                0,
                "FMET closure types disagree with FPRG value trees and behaviour rows",
            ));
        }
        programs.check_references()?;
        let validation = programs
            .validate()
            .map_err(|error| IrError::at(0, format!("program schema violation: {error}")))?;
        let expected_digest = digest_with_hash_field_zeroed(bytes)?;
        if metadata.content_sha256 != expected_digest {
            return Err(IrError::at(0, "FMET content SHA-256 mismatch"));
        }
        Ok(DecodedFeatureIr {
            image,
            strings,
            blocks,
            tags,
            sequence,
            biomes,
            programs,
            reachable_types,
            metadata,
            validation,
        })
    }

    /// Encodes known sections in canonical order.
    pub fn encode(&self) -> Result<Vec<u8>, IrError> {
        for required in CANONICAL_TAGS {
            if !self.sections.contains_key(&required) {
                return Err(IrError::at(0, format!("missing section {}", tag_name(required))));
            }
        }
        let body_len = CANONICAL_TAGS.iter().try_fold(0usize, |total, section_tag| {
            let payload = self.sections.get(section_tag)?;
            total.checked_add(SECTION_HEADER_LEN)?.checked_add(payload.len())
        });
        let total_len = body_len
            .and_then(|body| HEADER_LEN.checked_add(body))
            .filter(|&length| length <= MAX_IMAGE_BYTES)
            .ok_or_else(|| IrError::at(0, "GFIR length overflow or image size limit"))?;
        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.push(self.semantics);
        out.push(0);
        out.extend_from_slice(&(CANONICAL_TAGS.len() as u32).to_le_bytes());
        out.extend_from_slice(&(total_len as u32).to_le_bytes());
        for section_tag in CANONICAL_TAGS {
            let payload = &self.sections[&section_tag];
            let section_len =
                u32::try_from(payload.len()).map_err(|_| IrError::at(out.len(), "section length exceeds u32"))?;
            out.extend_from_slice(&section_tag.to_le_bytes());
            out.extend_from_slice(&section_len.to_le_bytes());
            out.extend_from_slice(payload);
        }
        let digest = digest_with_hash_field_zeroed(&out)?;
        let digest_offset = metadata_digest_offset(&out)?;
        out[digest_offset..digest_offset + digest.len()].copy_from_slice(&digest);
        Ok(out)
    }

    pub fn section(&self, section_tag: u32) -> Option<&[u8]> {
        self.sections.get(&section_tag).map(Vec::as_slice)
    }

    pub fn strings(&self) -> Result<StringTable, IrError> {
        Ok(StringTable::decode_section(
            self.section(TAG_STRINGS)
                .ok_or_else(|| IrError::at(0, "missing STRS"))?,
        )?)
    }

    pub fn sections(&self) -> impl Iterator<Item = Section> + '_ {
        CANONICAL_TAGS
            .iter()
            .filter_map(|tag| self.sections.get(tag).map(|bytes| Section::new(*tag, bytes.clone())))
    }
}

/// Recomputes the FMET content digest of an image in place (test and tooling helper: lets a mutated image be
/// internally consistent so that the deeper parsers, not the checksum, have to reject it).
pub fn refresh_digest(bytes: &mut [u8]) -> Result<(), IrError> {
    let digest = digest_with_hash_field_zeroed(bytes)?;
    let offset = metadata_digest_offset(bytes)?;
    bytes[offset..offset + 32].copy_from_slice(&digest);
    Ok(())
}

/// Hashes the full container after zeroing the 32-byte digest field in FMET.
pub(super) fn digest_with_hash_field_zeroed(bytes: &[u8]) -> Result<[u8; 32], IrError> {
    let digest_offset = metadata_digest_offset(bytes)?;
    Ok(super::sha256::digest_zeroed(bytes, digest_offset, 32))
}

fn metadata_digest_offset(bytes: &[u8]) -> Result<usize, IrError> {
    if bytes.len() < HEADER_LEN {
        return Err(IrError::at(0, "truncated GFIR header"));
    }
    let section_count =
        u32::from_le_bytes(bytes[8..12].try_into().map_err(|_| IrError::at(8, "header width"))?) as usize;
    let mut offset = HEADER_LEN;
    let mut digest_offset = None;
    for _ in 0..section_count {
        let header_end = offset
            .checked_add(SECTION_HEADER_LEN)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| IrError::at(offset, "truncated section header"))?;
        let section_tag = u32::from_le_bytes(
            bytes[offset..offset + 4]
                .try_into()
                .map_err(|_| IrError::at(offset, "tag width"))?,
        );
        let section_len = u32::from_le_bytes(
            bytes[offset + 4..header_end]
                .try_into()
                .map_err(|_| IrError::at(offset, "length width"))?,
        ) as usize;
        let end = header_end
            .checked_add(section_len)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| IrError::at(offset, "section length exceeds GFIR"))?;
        if section_tag == TAG_METADATA {
            if digest_offset.is_some() {
                return Err(IrError::at(offset, "duplicate FMET section"));
            }
            if section_len < 32 {
                return Err(IrError::at(offset, "FMET is too short to contain SHA-256"));
            }
            digest_offset = Some(end - 32);
        }
        offset = end;
    }
    let Some(digest_offset) = digest_offset else {
        return Err(IrError::at(offset, "missing FMET section"));
    };
    if offset != bytes.len() {
        return Err(IrError::at(offset, "missing FMET or trailing GFIR data"));
    }
    Ok(digest_offset)
}

fn tag_name(tag: u32) -> String {
    let bytes = tag.to_le_bytes();
    if bytes.iter().all(u8::is_ascii_graphic) {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        format!("0x{tag:08x}")
    }
}

struct Reader<'a, 'b> {
    bytes: &'a [u8],
    offset: usize,
    budget: &'b mut DecodeBudget,
}

impl<'a, 'b> Reader<'a, 'b> {
    fn new(bytes: &'a [u8], budget: &'b mut DecodeBudget) -> Self {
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
            .ok_or_else(|| self.error("truncated input"))?;
        let value = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, IrError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, IrError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, IrError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.offset
    }
    fn finish(&self) -> Result<(), IrError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(self.error("trailing bytes after GFIR sections"))
        }
    }
    fn error(&self, message: &str) -> IrError {
        IrError::at(self.offset, message)
    }
}

#[cfg(feature = "features-kernel")]
const PROFILE_GFIR_SHA256: &[(&str, &[&str])] = &[("26.3", &[CANONICAL_26_3_GFIR_SHA256])];

#[cfg(feature = "features-kernel")]
fn sha256_hex(bytes: &[u8]) -> String {
    use core::fmt::Write;
    let mut actual = String::with_capacity(64);
    for byte in super::sha256::digest_zeroed(bytes, 0, 0) {
        write!(&mut actual, "{byte:02x}").unwrap();
    }
    actual
}

/// Checks that an image is one of the oracle-validated GFIRs for `profile`.
#[cfg(feature = "features-kernel")]
pub fn validate_gfir_profile(bytes: &[u8], profile: &str, source: &str) -> Result<(), String> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "GFIR image loaded by {source} is {} bytes, maximum is {MAX_IMAGE_BYTES}",
            bytes.len()
        ));
    }
    let actual = sha256_hex(bytes);
    let Some((_, accepted)) = PROFILE_GFIR_SHA256.iter().find(|(name, _)| *name == profile) else {
        return Err(format!("unsupported GFIR profile {profile} loaded by {source}"));
    };
    if accepted.contains(&actual.as_str()) {
        return Ok(());
    }
    Err(format!(
        "non-canonical {profile} GFIR loaded by {source}: sha256={actual}; expected one of {}",
        accepted.join(",")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_image() -> FeatureIr {
        super::super::example::empty().unwrap()
    }

    #[test]
    fn canonical_round_trip_and_unknown_sections() {
        fn refresh_digest(bytes: &mut [u8]) {
            let section_count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            let mut offset = HEADER_LEN;
            let mut digest_offset = None;
            for _ in 0..section_count {
                let section_tag = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
                let section_len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
                if section_tag == TAG_METADATA {
                    digest_offset = Some(offset + SECTION_HEADER_LEN + section_len - 32);
                    break;
                }
                offset += SECTION_HEADER_LEN + section_len;
            }
            let digest_offset = digest_offset.unwrap();
            let digest = digest_with_hash_field_zeroed(bytes).unwrap();
            bytes[digest_offset..digest_offset + 32].copy_from_slice(&digest);
        }

        let image = empty_image();
        let bytes = image.encode().unwrap();
        assert_eq!(FeatureIr::decode(&bytes).unwrap().encode().unwrap(), bytes);
        let mut with_unknown = bytes.clone();
        with_unknown[8..12].copy_from_slice(&8u32.to_le_bytes());
        with_unknown[12..16].copy_from_slice(&((bytes.len() + SECTION_HEADER_LEN) as u32).to_le_bytes());
        with_unknown.extend_from_slice(&tag(b"XTRA").to_le_bytes());
        with_unknown.extend_from_slice(&0u32.to_le_bytes());
        refresh_digest(&mut with_unknown);
        let decoded = FeatureIr::decode(&with_unknown).unwrap();
        assert_eq!(decoded.encode().unwrap(), bytes);
        assert!(FeatureIr::decode_complete(&with_unknown).is_ok());

        // Canonical encoding drops unknown sections. The stored checksum
        // therefore validates the known canonical image, not the extension.
        let mut after_metadata = bytes.clone();
        after_metadata[8..12].copy_from_slice(&8u32.to_le_bytes());
        after_metadata[12..16].copy_from_slice(&((bytes.len() + SECTION_HEADER_LEN) as u32).to_le_bytes());
        after_metadata.extend_from_slice(&tag(b"XTRA").to_le_bytes());
        after_metadata.extend_from_slice(&0u32.to_le_bytes());
        refresh_digest(&mut after_metadata);
        assert_eq!(FeatureIr::decode(&after_metadata).unwrap().encode().unwrap(), bytes);
        assert!(FeatureIr::decode_complete(&after_metadata).is_ok());
    }

    #[test]
    fn rejects_corrupt_lengths_and_duplicates() {
        let bytes = empty_image().encode().unwrap();
        for end in 0..bytes.len() {
            assert!(FeatureIr::decode(&bytes[..end]).is_err());
        }
        let mut bad_len = bytes.clone();
        bad_len[12..16].copy_from_slice(&0u32.to_le_bytes());
        assert!(FeatureIr::decode(&bad_len).is_err());
        let mut duplicate = bytes.clone();
        duplicate[16 + SECTION_HEADER_LEN..20 + SECTION_HEADER_LEN].copy_from_slice(&TAG_STRINGS.to_le_bytes());
        assert!(FeatureIr::decode(&duplicate).is_err());
    }

    #[test]
    fn rejects_unknown_semantics_code() {
        let bytes = empty_image().encode().unwrap();
        let mut unsupported = bytes;
        unsupported[6] = FEATURE_SEMANTICS_CODE + 1;
        assert!(FeatureIr::decode(&unsupported)
            .unwrap_err()
            .to_string()
            .contains("unsupported feature semantics code"));
    }
}
