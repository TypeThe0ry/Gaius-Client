//! FEATURES IR loading job and per-instance decoded-image cache.
//!
//! Payload uses the generator-reference framing from [`crate::job`]. The
//! reply is six little-endian `u32` values (placed, configured, biomes,
//! states, tags, unsupported type count), followed by unsupported entries as
//! `u8 kind, u32 UTF-8 byte length, UTF-8 name`. Kind codes match
//! `gaius_worldgen::features::coverage::TypeKind`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gaius_kernel_abi::{KernelError, Status};
use gaius_worldgen::features::coverage::{is_parse_supported, TypeRef, EXEC_SUPPORTED};
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::{DecodedFeatureIr, FeatureIr};

use crate::job::{read_ref, Cursor, GeneratorRef};

const MAX_FEATURE_IMAGES: usize = 4;
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;

fn bad(message: impl Into<String>) -> KernelError {
    KernelError::new(Status::BadPayload, message)
}

/// Parsed tables retained with the image for follow-up feature work.
#[derive(Clone)]
struct LoadedFeatures {
    decoded: DecodedFeatureIr,
    environment: Option<Rc<ExecEnv>>,
    reply: Vec<u8>,
}

struct Entry {
    key: u32,
    hash: u64,
    features: LoadedFeatures,
}

#[derive(Default)]
struct Cache {
    entries: Vec<Entry>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

fn decode_image(bytes: &[u8]) -> Result<LoadedFeatures, KernelError> {
    let decoded = FeatureIr::decode_complete(bytes).map_err(|error| bad(format!("bad feature IR: {error}")))?;
    let placed_count = decoded.programs.placed_count();
    let configured_count = decoded.programs.nodes.len() - placed_count;

    let mut unsupported: BTreeSet<TypeRef> = BTreeSet::new();
    for type_ref in &decoded.reachable_types {
        if !is_parse_supported(type_ref.kind, &type_ref.name) || !EXEC_SUPPORTED.contains(type_ref) {
            unsupported.insert(type_ref.clone());
        }
    }
    let reply = encode_reply(
        placed_count,
        configured_count,
        decoded.biomes.biomes.len(),
        decoded.blocks.states.len(),
        decoded.tags.tags.len(),
        &unsupported,
    )?;
    Ok(LoadedFeatures {
        decoded,
        environment: None,
        reply,
    })
}

fn encode_reply(
    placed: usize,
    configured: usize,
    biomes: usize,
    states: usize,
    tags: usize,
    unsupported: &BTreeSet<TypeRef>,
) -> Result<Vec<u8>, KernelError> {
    let mut out = Vec::with_capacity(24 + unsupported.len() * 32);
    for count in [placed, configured, biomes, states, tags, unsupported.len()] {
        let count = u32::try_from(count).map_err(|_| bad("feature count exceeds u32"))?;
        out.extend_from_slice(&count.to_le_bytes());
    }
    for type_ref in unsupported {
        let name = type_ref.name.as_bytes();
        let length = u32::try_from(name.len()).map_err(|_| bad("feature type name exceeds u32"))?;
        if out.len().saturating_add(5).saturating_add(name.len()) > MAX_REPLY_BYTES {
            return Err(bad("feature load reply exceeds size limit"));
        }
        out.push(type_ref.kind as u8);
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(name);
    }
    Ok(out)
}

fn cached(r: &GeneratorRef<'_>) -> Result<Vec<u8>, KernelError> {
    if let Some(bytes) = r.ir {
        gaius_worldgen::features::ir::validate_gfir_profile(bytes, "26.3", "FEATURES metadata job").map_err(bad)?;
    }
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let found = cache
            .entries
            .iter()
            .position(|entry| entry.key == r.key && entry.hash == r.hash);
        if let Some(index) = found {
            let entry = cache.entries.remove(index);
            let reply = entry.features.reply.clone();
            cache.entries.push(entry);
            return Ok(reply);
        }
        let Some(bytes) = r.ir else {
            return Err(bad(format!("features-missing:{}:{:016x}", r.key, r.hash)));
        };
        let features = decode_image(bytes)?;
        cache.entries.retain(|entry| entry.key != r.key);
        if cache.entries.len() >= MAX_FEATURE_IMAGES {
            cache.entries.remove(0);
        }
        let reply = features.reply.clone();
        cache.entries.push(Entry {
            key: r.key,
            hash: r.hash,
            features,
        });
        Ok(reply)
    })
}

/// Retrieves the execution view from the same cache populated by `load_features`.
/// Compilation stays lazy so parse-complete images with unsupported execution tables can still report coverage.
pub(crate) fn environment(reference: &GeneratorRef<'_>) -> Result<Rc<ExecEnv>, KernelError> {
    cached(reference)?;
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache
            .entries
            .iter_mut()
            .find(|entry| entry.key == reference.key && entry.hash == reference.hash)
            .ok_or_else(|| bad("feature cache entry disappeared"))?;
        if let Some(environment) = &entry.features.environment {
            return Ok(Rc::clone(environment));
        }
        let environment = Rc::new(
            ExecEnv::new(entry.features.decoded.clone()).map_err(|error| bad(format!("placement-declined:{error}")))?,
        );
        entry.features.environment = Some(Rc::clone(&environment));
        Ok(environment)
    })
}

/// Decodes or retrieves a cached FEATURES image and returns its counts and unsupported list.
pub fn load_features(payload: &[u8]) -> Result<Vec<u8>, KernelError> {
    let mut cursor = Cursor::new(payload);
    let reference = read_ref(&mut cursor)?;
    if cursor.remaining() != 0 {
        return Err(bad("trailing bytes after feature image reference"));
    }
    cached(&reference)
}

/// Clears the per-instance cache for native tests.
pub fn clear_cache() {
    CACHE.with(|cache| cache.borrow_mut().entries.clear());
}

#[cfg(test)]
mod tests {
    use super::*;
    use gaius_kernel_abi::Status;
    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/26.3/features/wp3");

    fn test_image() -> Vec<u8> {
        std::fs::read(format!("{FIXTURES}/gfir-26.3.bin")).unwrap()
    }

    fn reference(key: u32, bytes: &[u8], inline: bool) -> Vec<u8> {
        let mut payload = Vec::new();
        crate::job::write_ref(&mut payload, key, bytes, inline);
        payload
    }

    #[test]
    fn loads_counts_and_reuses_cached_ir() {
        clear_cache();
        let bytes = test_image();
        let reply = load_features(&reference(41, &bytes, true)).unwrap();
        assert!(reply.len() >= 24);
        assert!(u32::from_le_bytes(reply[0..4].try_into().unwrap()) > 0);
        assert!(u32::from_le_bytes(reply[4..8].try_into().unwrap()) > 0);
        assert_eq!(load_features(&reference(41, &bytes, false)).unwrap(), reply);
    }

    #[test]
    fn rejects_unregistered_valid_gfir_with_a_clear_error() {
        clear_cache();
        let error = load_features(&reference(43, &crate::job::unregistered_valid_gfir(), true)).unwrap_err();
        assert_eq!(error.status, Status::BadPayload);
        assert!(error.message.contains("non-canonical 26.3 GFIR"), "{}", error.message);
    }

    #[test]
    fn rejects_missing_cache_entry_and_trailing_payload() {
        clear_cache();
        let bytes = test_image();
        assert_eq!(
            load_features(&reference(42, &bytes, false)).unwrap_err().status,
            Status::BadPayload
        );
        let mut payload = reference(42, &bytes, true);
        payload.push(1);
        assert_eq!(load_features(&payload).unwrap_err().status, Status::BadPayload);
    }
}
