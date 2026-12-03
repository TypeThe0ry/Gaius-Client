//! Small synthetic GFIR image for JVM-free loader and codec tests.

use super::biomes::FeatureSequence;
use super::blocks::BlockTable;
use super::ir::{
    digest_with_hash_field_zeroed, FeatureIr, IrError, Section, TAG_BIOMES, TAG_BLOCKS, TAG_METADATA, TAG_PROGRAM,
    TAG_SEQUENCE, TAG_STRINGS, TAG_TAGS,
};
use super::program::ProgramTable;
use super::tags::TagTable;
use super::value::StringTable;

/// Produces a valid empty image with six prefix slots and no world data.
pub fn empty() -> Result<FeatureIr, IrError> {
    let provisional = build_empty([0; 32])?;
    let provisional_bytes = provisional.encode()?;
    let digest = digest_with_hash_field_zeroed(&provisional_bytes)?;
    build_empty(digest)
}

fn build_empty(digest: [u8; 32]) -> Result<FeatureIr, IrError> {
    let strings = StringTable::default();
    let blocks = BlockTable::new(Vec::new(), Vec::new())?;
    let tags = TagTable::default();
    let sequence = FeatureSequence {
        steps: vec![Vec::new(); 6],
    };
    let biomes = super::biomes::BiomeTable::default();
    let programs = ProgramTable::default();

    let mut metadata = Vec::with_capacity(64);
    metadata.extend_from_slice(&6u32.to_le_bytes());
    for _ in 0..5 {
        metadata.extend_from_slice(&0u32.to_le_bytes());
    }
    metadata.extend_from_slice(&0u32.to_le_bytes()); // closure types
    metadata.extend_from_slice(&0u32.to_le_bytes()); // behavior classes
    metadata.extend_from_slice(&digest);

    FeatureIr::new(
        1,
        [
            Section::new(TAG_STRINGS, strings.encode_section()?),
            Section::new(TAG_BLOCKS, blocks.encode(&strings)?),
            Section::new(TAG_TAGS, tags.encode(&strings, 0)?),
            Section::new(TAG_BIOMES, biomes.encode(&strings, &sequence, 0)?),
            Section::new(TAG_SEQUENCE, sequence.encode(0)?),
            Section::new(TAG_PROGRAM, programs.encode(&strings)?),
            Section::new(TAG_METADATA, metadata),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_image(digest: [u8; 32]) -> FeatureIr {
        use super::super::coverage::TypeKind;
        use super::super::program::{ProgramKind, ProgramNode};
        use super::super::value::Value;

        let strings = StringTable::new([
            "ExampleBlock".to_owned(),
            "minecraft:no_op".to_owned(),
            "minecraft:sample".to_owned(),
            "type".to_owned(),
        ]);
        let blocks = BlockTable::new(Vec::new(), Vec::new()).unwrap();
        let tags = TagTable::default();
        let sequence = FeatureSequence {
            steps: vec![Vec::new(); 6],
        };
        let biomes = super::super::biomes::BiomeTable::default();
        let programs = ProgramTable {
            nodes: vec![ProgramNode {
                kind: ProgramKind::Configured,
                name: Some("minecraft:sample".into()),
                value: Value::Map(vec![("type".into(), Value::Str("minecraft:no_op".into()))]),
            }],
        };
        let mut metadata = Vec::with_capacity(64);
        metadata.extend_from_slice(&6u32.to_le_bytes()); // from step
        metadata.extend_from_slice(&0u32.to_le_bytes()); // placed
        metadata.extend_from_slice(&1u32.to_le_bytes()); // configured
        metadata.extend_from_slice(&0u32.to_le_bytes()); // biomes
        metadata.extend_from_slice(&0u32.to_le_bytes()); // states
        metadata.extend_from_slice(&0u32.to_le_bytes()); // tags
        metadata.extend_from_slice(&1u32.to_le_bytes()); // closure type count
        metadata.push(TypeKind::Feature as u8);
        metadata.extend_from_slice(&strings.index_of("minecraft:no_op").unwrap().to_le_bytes());
        metadata.extend_from_slice(&1u32.to_le_bytes()); // behavior count
        metadata.extend_from_slice(&strings.index_of("ExampleBlock").unwrap().to_le_bytes());
        metadata.push(0); // no survival or shape override
        metadata.extend_from_slice(&digest);

        FeatureIr::new(
            1,
            [
                Section::new(TAG_STRINGS, strings.encode_section().unwrap()),
                Section::new(TAG_BLOCKS, blocks.encode(&strings).unwrap()),
                Section::new(TAG_TAGS, tags.encode(&strings, 0).unwrap()),
                Section::new(TAG_BIOMES, biomes.encode(&strings, &sequence, 0).unwrap()),
                Section::new(TAG_SEQUENCE, sequence.encode(1).unwrap()),
                Section::new(TAG_PROGRAM, programs.encode(&strings).unwrap()),
                Section::new(TAG_METADATA, metadata),
            ],
        )
        .unwrap()
    }

    #[test]
    fn synthetic_image_decodes_all_typed_sections() {
        let bytes = empty().unwrap().encode().unwrap();
        let decoded = FeatureIr::decode_complete(&bytes).unwrap();
        assert_eq!(decoded.image.encode().unwrap(), bytes);
        assert_eq!(decoded.sequence.steps.len(), 6);
        assert_eq!(decoded.metadata.from_step, 6);
        assert!(decoded.blocks.states.is_empty());
        assert!(decoded.tags.tags.is_empty());
    }

    #[test]
    fn seeded_mutations_and_truncations_fail_without_panicking() {
        let provisional = sample_image([0; 32]).encode().unwrap();
        let digest = digest_with_hash_field_zeroed(&provisional).unwrap();
        let valid = sample_image(digest).encode().unwrap();
        assert!(FeatureIr::decode_complete(&valid).is_ok());

        fn payload_offset(bytes: &[u8], wanted: u32) -> usize {
            let section_count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
            let mut offset = super::super::ir::HEADER_LEN;
            for _ in 0..section_count {
                let section_tag = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
                let length = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
                if section_tag == wanted {
                    return offset + super::super::ir::SECTION_HEADER_LEN;
                }
                offset += super::super::ir::SECTION_HEADER_LEN + length;
            }
            panic!("missing section {wanted}");
        }

        fn refresh_digest(bytes: &mut [u8]) {
            let digest_offset = bytes.len() - 32;
            let digest = digest_with_hash_field_zeroed(bytes).unwrap();
            bytes[digest_offset..digest_offset + 32].copy_from_slice(&digest);
        }

        let strings = payload_offset(&valid, super::super::ir::TAG_STRINGS);
        let blocks = payload_offset(&valid, super::super::ir::TAG_BLOCKS);
        let tags = payload_offset(&valid, super::super::ir::TAG_TAGS);
        let biomes = payload_offset(&valid, super::super::ir::TAG_BIOMES);
        let sequence = payload_offset(&valid, super::super::ir::TAG_SEQUENCE);
        let programs = payload_offset(&valid, super::super::ir::TAG_PROGRAM);
        let metadata = payload_offset(&valid, super::super::ir::TAG_METADATA);
        let invalid_edits: Vec<(usize, Vec<u8>)> = vec![
            (4, u16::MAX.to_le_bytes().to_vec()),
            (6, vec![2]),
            (strings, u32::MAX.to_le_bytes().to_vec()),
            (blocks, 1u32.to_le_bytes().to_vec()),
            (tags, 1u32.to_le_bytes().to_vec()),
            (biomes, 1u32.to_le_bytes().to_vec()),
            (sequence, 65u32.to_le_bytes().to_vec()),
            (programs, u32::MAX.to_le_bytes().to_vec()),
            (metadata, 7u32.to_le_bytes().to_vec()),
            (metadata + 4, 1u32.to_le_bytes().to_vec()),
            (metadata + 8, 2u32.to_le_bytes().to_vec()),
            (metadata + 12, 1u32.to_le_bytes().to_vec()),
            (metadata + 16, 1u32.to_le_bytes().to_vec()),
            (metadata + 20, 1u32.to_le_bytes().to_vec()),
            (metadata + 24, u32::MAX.to_le_bytes().to_vec()),
            (metadata + 28, vec![u8::MAX]),
            (metadata + 29, u32::MAX.to_le_bytes().to_vec()),
            (metadata + 33, u32::MAX.to_le_bytes().to_vec()),
            (metadata + 41, vec![0x10]),
        ];

        let mut state = 0x7f4a_7c15u32;
        for iteration in 0..100_000usize {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let mut candidate = valid.clone();
            if iteration % 2 == 0 {
                let index = state as usize % candidate.len();
                let bit = 1u8 << ((state >> 24) & 7);
                candidate[index] ^= bit;
            } else if iteration % 4 == 1 {
                let end = state as usize % candidate.len();
                candidate.truncate(end);
            } else {
                let (offset, replacement) = &invalid_edits[(state as usize) % invalid_edits.len()];
                candidate[*offset..*offset + replacement.len()].copy_from_slice(replacement);
                refresh_digest(&mut candidate);
            }
            let outcome = std::panic::catch_unwind(|| FeatureIr::decode_complete(&candidate));
            assert!(outcome.is_ok(), "decoder panicked on mutation {iteration}");
            assert!(outcome.unwrap().is_err(), "mutation {iteration} was accepted");
        }
    }
}
