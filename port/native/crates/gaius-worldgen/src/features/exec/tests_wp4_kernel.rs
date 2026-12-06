//! WP4 tests of the kernel job (frame in, diff out), the environment facts it adds, and the golden facts of the JVM.

use std::collections::{BTreeMap, BTreeSet};

use super::blockfacts::{flag, POI_BLOCKS};
use super::diff::validate_diff;
use super::env::StateId;
use super::feature::{FeatureCtx, FeatureSlot, Implemented};
use super::kernel::{Kernel, Mode};
use super::testing::{env, fixture_dir};
use super::world::SnapshotWorld;
use super::world::TickKind;
use super::ExecError;
use crate::features::pos::BlockPos;
use crate::features::program::ProgramKind;
use crate::features::random::WorldgenRandom;
use crate::features::value::Value;
use gaius_noise::random::RandomKind;

const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/26.3/features/wp4/state-flags.txt"
);

fn frame(name: &str) -> Vec<u8> {
    std::fs::read(fixture_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn state_facts_equal_the_jvm_golden() {
    let e = env();
    let text = std::fs::read_to_string(GOLDEN).unwrap();
    let mut defaults: BTreeMap<String, u32> = BTreeMap::new();
    let mut poi: Vec<(u32, String)> = Vec::new();
    let mut post: BTreeMap<u32, u8> = BTreeMap::new();
    for line in text.lines() {
        let p: Vec<&str> = line.split(' ').collect();
        match p[0] {
            "D" => {
                defaults.insert(p[1].to_owned(), p[2].parse().unwrap());
            }
            "P" => poi.push((p[1].parse().unwrap(), p[2].to_owned())),
            "Q" => {
                post.insert(p[1].parse().unwrap(), p[2].parse().unwrap());
            }
            _ => {}
        }
    }
    // default states: every block the kernel can name must agree with Block.defaultBlockState(); a block without
    // properties always resolves
    let (mut resolved, mut declined) = (0, 0);
    for (bi, b) in e.ir.blocks.blocks.iter().enumerate() {
        let want = *defaults
            .get(&b.name)
            .unwrap_or_else(|| panic!("{} missing from the golden", b.name));
        match e.default_state(bi as u32) {
            Ok(id) => {
                assert_eq!(u32::from(id), want, "default state of {}", b.name);
                resolved += 1;
            }
            Err(ExecError::Unsupported(_)) => {
                assert!(
                    !b.properties.is_empty(),
                    "{} has no properties but did not resolve",
                    b.name
                );
                declined += 1;
            }
            Err(other) => panic!("{}: {other}", b.name),
        }
    }
    // since the WP6 baker extension every block resolves through the baked `DEFAULT_STATE` flag
    assert!(
        resolved > 1000 && declined == 0,
        "resolved {resolved}, declined {declined}"
    );
    // points of interest: every POI state belongs to a listed block, and the list names only real blocks
    let listed: BTreeSet<&str> = POI_BLOCKS.iter().copied().collect();
    for (id, name) in &poi {
        assert!(
            listed.contains(name.as_str()),
            "{name} (state {id}) has a POI but is not in POI_BLOCKS"
        );
        assert!(e.tables.flags[*id as usize] & flag::POI_BLOCK != 0);
    }
    let with_poi: BTreeSet<&str> = poi.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(
        with_poi, listed,
        "POI_BLOCKS is exactly the set of blocks that have a POI state"
    );
    // post-processing positions, both directions
    for (id, f) in e.tables.flags.iter().enumerate() {
        let got = if f & flag::POST_SELF != 0 {
            Some(0)
        } else if f & flag::POST_ABOVE != 0 {
            Some(1)
        } else {
            None
        };
        assert_eq!(
            got,
            post.get(&(id as u32)).copied(),
            "post-process position of state {id}"
        );
    }
    assert_eq!(post.len(), 4);
}

#[test]
fn the_overworld_features_of_the_implemented_types_compile_and_nothing_is_broken() {
    let e = env();
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let (mut not_implemented, mut broken) = (0, Vec::new());
    let mut implemented_total = 0;
    for (i, node) in e.ir.programs.nodes.iter().enumerate() {
        if node.kind != ProgramKind::Placed {
            continue;
        }
        match e.feature(i) {
            Some(FeatureSlot::Implemented(f)) => {
                implemented_total += 1;
                *counts.entry(f.type_name()).or_default() += 1;
            }
            Some(FeatureSlot::NotImplemented(_)) => not_implemented += 1,
            Some(FeatureSlot::Broken(err)) => broken.push((node.name.clone(), err.clone())),
            None => panic!("placed program {i} has no feature slot"),
        }
    }
    assert!(broken.is_empty(), "{broken:?}");
    assert_eq!(counts.get("ore"), Some(&COUNT_ORE), "{counts:?}");
    assert_eq!(counts.get("disk"), Some(&COUNT_DISK));
    assert_eq!(counts.get("spring_feature"), Some(&COUNT_SPRING));
    assert_eq!(
        counts.get("scattered_ore"),
        None,
        "the overworld data has no scattered ore"
    );
    assert_eq!(not_implemented + implemented_total, 256);
    assert_eq!(
        Kernel::unimplemented_names(e),
        Vec::<String>::new(),
        "all named programs in the canonical image, including generic sculk vein growth, compile"
    );
}

/// Counts for the ore, disk and spring families only. The exact named skip list is pinned separately above.
const COUNT_ORE: usize = 30;
const COUNT_DISK: usize = 4;
const COUNT_SPRING: usize = 3;

#[test]
fn strict_mode_runs_the_tree_frame_and_partial_mode_replays_it() {
    let e = env();
    let f = frame("chunk-12345-0-0.fsn1");
    let mut kernel = Kernel::new(e);
    let strict = kernel.run(&f, Mode::Strict, false).unwrap();
    assert_eq!(strict.diff.len(), 18_904);
    validate_diff(&strict.diff).unwrap();
    let out = kernel.run(&f, Mode::Partial, false).unwrap();
    // The WP6M canonical image runs every supported program in the fixed chunk.
    assert_eq!((out.ran, out.skipped), (52, 0));
    assert_eq!(out.ran + out.skipped, out.trace.segments.len() + out.skipped);
    assert!(out.trace.segments.iter().all(|s| s.step >= 6));
    let summary = validate_diff(&out.diff).unwrap();
    assert_eq!((summary.cx, summary.cz), (0, 0));
    assert!(summary.sections > 10 && summary.voxels > 100);
}

#[test]
fn a_reused_world_gives_the_diff_of_a_fresh_one_for_every_frame_in_any_order() {
    let e = env();
    let names = [
        "chunk-12345-0-0.fsn1",
        "chunk-20260930-3-2.fsn1",
        "chunk-987654321-1-1.fsn1",
    ];
    let fresh: Vec<Vec<u8>> = names
        .iter()
        .map(|n| Kernel::new(e).run(&frame(n), Mode::Partial, false).unwrap().diff)
        .collect();
    let mut shared = Kernel::new(e);
    for round in 0..2 {
        for idx in [2, 0, 1, 1, 0, 2] {
            let got = shared.run(&frame(names[idx]), Mode::Partial, false).unwrap().diff;
            assert_eq!(got, fresh[idx], "round {round} frame {idx}");
        }
    }
}

#[test]
fn damaged_and_lit_frames_decline_without_panicking() {
    let e = env();
    let f = frame("chunk-12345-0-0.fsn1");
    let mut kernel = Kernel::new(e);
    let mut declined = 0;
    let mut state = 0x1234_5678_9abc_def1u64;
    let rounds: usize = std::env::var("GAIUS_FEATURES_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    for round in 0..rounds {
        let mut g = f.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        match round % 3 {
            0 => g.truncate((state as usize) % g.len()),
            1 => {
                let at = (state as usize) % g.len();
                g[at] ^= 1 << ((state >> 40) % 8);
            }
            _ => {
                let at = (state as usize) % 64;
                g[at] = (state >> 20) as u8;
            }
        }
        match kernel.run(&g, Mode::Partial, false) {
            Ok(out) => {
                validate_diff(&out.diff).unwrap();
            }
            Err(_) => declined += 1,
        }
    }
    assert!(declined > rounds / 3, "declined {declined} of {rounds}");
    eprintln!("damaged frames: {declined} of {rounds} declined, the rest produced a valid diff, 0 panics");
    // a window with a chunk at INITIALIZE_LIGHT: the first chunk record's status byte (the header is 47 bytes)
    let mut lit = f.clone();
    lit[47] = 6;
    assert!(matches!(
        kernel.run(&lit, Mode::Partial, false),
        Err(ExecError::Unsupported(_))
    ));
    // the kernel still works afterwards
    assert!(kernel.run(&f, Mode::Partial, false).is_ok());
}

#[test]
fn initialized_light_requires_replay_and_later_statuses_still_decline() {
    let f = frame("chunk-12345-0-0.fsn1");
    let mut kernel = Kernel::new(env());
    let original = kernel.run(&f, Mode::Strict, false).unwrap().diff;
    let mut lit = f.clone();
    lit[46] |= 2;
    lit[47] = 6;
    let replay = kernel.run(&lit, Mode::Strict, false).unwrap().diff;
    assert!(replay.ends_with(b"FLR1"));
    validate_diff(&replay).unwrap();
    assert!(validate_diff(&replay[..replay.len() - 1]).is_err());
    lit[47] = 7;
    assert!(matches!(
        kernel.run(&lit, Mode::Strict, false),
        Err(ExecError::Unsupported(_))
    ));
    assert_eq!(kernel.run(&f, Mode::Strict, false).unwrap().diff, original);

    // FLAG_LIGHT_REPLAY_FEATURES (bit 2): records FLR1 writes/brightness for FEATURES neighbours (k != 4)
    // so an in-flight FEATURES -> INITIALIZE_LIGHT transition can replay losslessly, while still requiring
    // FLAG_LIGHT_REPLAY (bit 1) when a chunk is already INITIALIZE_LIGHT at snapshot time.
    let mut feat = f.clone();
    feat[46] = (feat[46] & !2) | 4;
    feat[47] = 5; // neighbour 0 at FEATURES
    let feat_replay = kernel.run(&feat, Mode::Strict, false).unwrap().diff;
    assert!(feat_replay.ends_with(b"FLR1"));
    validate_diff(&feat_replay).unwrap();
    let wrapped = kernel.wrap_checked_diff(feat_replay.clone());
    assert_eq!(&wrapped[..4], b"HGV2");
    assert_eq!(u32::from_le_bytes(wrapped[12..16].try_into().unwrap()), 3);
    let base_len = u32::from_le_bytes(feat_replay[feat_replay.len() - 8..feat_replay.len() - 4].try_into().unwrap()) as usize;
    assert_eq!(&feat_replay[..base_len], original.as_slice());
    let mut only_feat_on_lit = f.clone();
    only_feat_on_lit[46] = (only_feat_on_lit[46] & !2) | 4;
    only_feat_on_lit[47] = 6; // INITIALIZE_LIGHT without FLAG_LIGHT_REPLAY
    assert!(matches!(
        kernel.run(&only_feat_on_lit, Mode::Strict, false),
        Err(ExecError::Unsupported(_))
    ));
}

const SNAPSHOT_HEADER_LEN: usize = 47;
const V2_AREA_LEN: usize = 24;
const V2_CUTOFF_OFFSET: usize = SNAPSHOT_HEADER_LEN + V2_AREA_LEN;
const V2_CITY_ID: &[u8] = b"minecraft:ancient_city";

fn append_v2_digest(bytes: &mut Vec<u8>) {
    bytes.extend(crate::features::sha256::digest_zeroed(bytes, 0, 0));
}

fn append_v2_count(bytes: &mut Vec<u8>, mut n: usize) {
    while n >= 128 {
        bytes.push((n as u8 & 127) | 128);
        n >>= 7;
    }
    bytes.push(n as u8);
}

type V2Start<'a> = (i32, i32, &'a [[i32; 6]]);

fn make_v2(v1: &[u8], area: [i32; 6], starts: &[V2Start<'_>]) -> Vec<u8> {
    make_v2_with_bindings(v1, area, starts, starts)
}

fn make_v2_with_bindings(v1: &[u8], area: [i32; 6], starts: &[V2Start<'_>], bindings: &[V2Start<'_>]) -> Vec<u8> {
    let mut v2 = v1[..SNAPSHOT_HEADER_LEN].to_vec();
    v2[4] = 2;
    v2.extend(area.into_iter().flat_map(i32::to_le_bytes));
    v2.push(8);
    append_v2_starts(&mut v2, starts);
    v2.extend(b"SRB1");
    append_v2_starts(&mut v2, bindings);
    v2.extend_from_slice(&v1[SNAPSHOT_HEADER_LEN..]);
    append_v2_digest(&mut v2);
    v2
}

fn append_v2_starts(v2: &mut Vec<u8>, starts: &[V2Start<'_>]) {
    append_v2_count(v2, starts.len());
    for &(cx, cz, pieces) in starts {
        v2.extend(cx.to_le_bytes());
        v2.extend(cz.to_le_bytes());
        v2.extend(V2_CITY_ID);
        let mut bounds = pieces.first().copied().unwrap_or([0; 6]);
        for piece in pieces {
            for axis in 0..3 {
                bounds[axis] = bounds[axis].min(piece[axis]);
                bounds[axis + 3] = bounds[axis + 3].max(piece[axis + 3]);
            }
        }
        v2.extend(bounds.into_iter().flat_map(i32::to_le_bytes));
        append_v2_count(v2, pieces.len());
        for piece in pieces {
            v2.extend(piece.iter().flat_map(|c| c.to_le_bytes()));
        }
    }
}

fn make_rng_v3(base: &[u8], lo: i64, hi: i64, phase: u8) -> Vec<u8> {
    let mut frame = base[..SNAPSHOT_HEADER_LEN].to_vec();
    frame[4] = 3;
    frame.extend(lo.to_le_bytes());
    frame.extend(hi.to_le_bytes());
    frame.push(phase);
    let end = if base[4] == 2 { base.len() - 32 } else { base.len() };
    frame.extend_from_slice(&base[SNAPSHOT_HEADER_LEN..end]);
    append_v2_digest(&mut frame);
    frame
}

#[test]
fn fsn1_v3_rng_restores_and_clears_between_jobs() {
    let env = env();
    let v1 = frame("chunk-12345-0-0.fsn1");
    let area = [0, -63, 0, 15, 319, 15];
    let v2 = make_v2(&v1, area, &[(0, 0, &[area])]);
    let (lo, hi) = (-0x0123_4567_89ab_cdef, 0x0123_4567_89ab_cdef);
    let mut world = SnapshotWorld::decode(&v1, env).unwrap();
    let fresh = world.with_region_random(|r| r.next_long());
    for (base, phase, suffix) in [(&v1, 0, 6), (&v2, 1, 8)] {
        let v3 = make_rng_v3(base, lo, hi, phase);
        world.decode_into(&v3, env).unwrap();
        assert_eq!(world.suffix_from(), suffix);
        let mut expected = gaius_noise::random::XoroshiroRandom::from_parts(lo, hi);
        assert_ne!(fresh, expected.clone().next_long());
        world.with_region_random(|actual| {
            for _ in 0..16 {
                assert_eq!(actual.next_long(), expected.next_long());
                assert_eq!(actual.next_boolean(), expected.next_boolean());
            }
        });
        world.decode_into(base, env).unwrap();
        assert_eq!(world.with_region_random(|r| r.next_long()), fresh);
    }
}

#[test]
fn fsn1_v3_rng_rejects_invalid_records() {
    let env = env();
    let v1 = frame("chunk-12345-0-0.fsn1");
    let mut bad_digest = make_rng_v3(&v1, -3, 1, 0);
    bad_digest[SNAPSHOT_HEADER_LEN] ^= 1;
    let mut short = bad_digest[..SNAPSHOT_HEADER_LEN + 15].to_vec();
    append_v2_digest(&mut short);
    for invalid in [bad_digest, short, make_rng_v3(&v1, 0, 0, 0), make_rng_v3(&v1, 1, 1, 2)] {
        assert!(matches!(
            SnapshotWorld::decode(&invalid, env),
            Err(ExecError::Snapshot(_))
        ));
    }
    let area = [0, -63, 0, 15, 319, 15];
    let invalid_phase = make_v2(&v1, area, &[(0, 0, &[])]);
    let invalid = make_rng_v3(&invalid_phase, -3, 1, 1);
    assert!(matches!(
        SnapshotWorld::decode(&invalid, env),
        Err(ExecError::StructureReference(_))
    ));
}

#[test]
fn fsn1_binds_complete_start_records_to_the_center_reference_set() {
    let v1 = frame("chunk-12345-0-0.fsn1");
    let area = [0, -63, 0, 15, 319, 15];
    let inside = [area, [1, -62, 1, 3, 20, 3]];
    let outside = [[16, -60, 16, 20, -55, 20]];
    let changed = [area, [1, -62, 1, 4, 20, 3]];
    let reversed = [inside[1], inside[0]];
    let a = (1, 1, inside.as_slice());
    let b = (2, 2, outside.as_slice());
    let extra = (3, 3, outside.as_slice());
    let changed_a = (1, 1, changed.as_slice());
    let reordered_a = (1, 1, reversed.as_slice());
    let swapped = [(b.0, b.1, a.2), (a.0, a.1, b.2)];
    let claims = [a, b];
    let control = make_v2_with_bindings(&v1, area, &claims, &[b, a]);
    let mut kernel = Kernel::new(env());
    let expected = kernel.run(&control, Mode::Strict, false).unwrap().diff;
    assert!(!expected.is_empty());

    type Mutation<'a> = (&'a str, &'a [V2Start<'a>], &'a [V2Start<'a>]);
    let mutations: [Mutation<'_>; 11] = [
        ("swapped owners", &swapped, &claims),
        ("omitted nonintersecting reference", &[a], &claims),
        ("extra real-looking reference", &[a, b, extra], &claims),
        ("duplicate claimed owner", &[a, a], &claims),
        ("unexpected in-radius owner", &[a, extra], &claims),
        ("changed piece box", &[changed_a, b], &claims),
        ("changed piece order", &[reordered_a, b], &claims),
        ("duplicate authoritative owner", &claims, &[b, b]),
        ("omitted authoritative reference", &claims, &[a]),
        ("extra authoritative reference", &claims, &[a, b, extra]),
        ("authoritative owner and box mismatch", &claims, &swapped),
    ];
    let mut bad_frames: Vec<_> = mutations
        .into_iter()
        .map(|(label, entries, witness)| (label, make_v2_with_bindings(&v1, area, entries, witness)))
        .collect();
    let owner_x = V2_CUTOFF_OFFSET + 2;
    let record_bytes = 8 + V2_CITY_ID.len() + 24 + 1;
    let binding = owner_x + 2 * record_bytes + 3 * 24;
    assert_eq!(&control[binding..binding + 4], b"SRB1");
    let mut stale = control.clone();
    stale[owner_x] ^= 1;
    bad_frames.push(("stale digest", stale));
    for (label, offset) in [
        ("bad binding marker", binding),
        ("bad bound structure id", binding + 5 + 8),
        ("changed claimed start bounds", owner_x + 8 + V2_CITY_ID.len()),
        ("changed bound start bounds", binding + 5 + 8 + V2_CITY_ID.len()),
    ] {
        let mut bad = control[..control.len() - 32].to_vec();
        bad[offset] ^= 1;
        append_v2_digest(&mut bad);
        bad_frames.push((label, bad));
    }
    let mut legacy = control[..binding].to_vec();
    legacy.extend_from_slice(&v1[SNAPSHOT_HEADER_LEN..]);
    append_v2_digest(&mut legacy);
    bad_frames.push(("missing binding block", legacy));

    assert_eq!(bad_frames.len(), 17);
    for (label, bad) in bad_frames {
        let v3 = if label == "stale digest" {
            let mut v3 = make_rng_v3(&control, 37, 29, 1);
            v3[owner_x + 17] = bad[owner_x];
            v3
        } else {
            make_rng_v3(&bad, 37, 29, 1)
        };
        for candidate in [&bad, &v3] {
            let Err(error) = kernel.run(candidate, Mode::Strict, false) else {
                panic!("invalid structure reference accepted: {label}");
            };
            assert!(matches!(error, ExecError::StructureReference(_)), "{label}: {error}");
        }
        assert_eq!(kernel.run(&control, Mode::Strict, false).unwrap().diff, expected);
    }
}

#[test]
fn fsn1_v2_validates_ancient_city_metadata() {
    let v1 = frame("chunk-12345-0-0.fsn1");
    let area = [0, -63, 0, 15, 319, 15];
    let touch = [15, 319, 15, 16, 320, 16];
    let outside = [16, -60, 0, 20, -55, 15];
    let start = (8, -8, &[touch][..]);
    let good = make_v2(&v1, area, &[start]);
    let starts_offset = V2_CUTOFF_OFFSET + 1;
    let id_offset = starts_offset + 1 + 8;
    let pieces_offset = id_offset + V2_CITY_ID.len() + 24;
    let mut corruptions = Vec::new();
    for (label, offset, value) in [
        ("version", 4, 3),
        ("generation height", 17, 25),
        ("minimum section", 13, 0xfd),
        ("no generate structures flag", 46, 2),
        ("suffix too early", V2_CUTOFF_OFFSET, 7),
        ("suffix too late", V2_CUTOFF_OFFSET, 9),
        ("different structure id", id_offset, b'x'),
        ("piece outside its start", pieces_offset - 12, 15),
    ] {
        let mut bad = good.clone();
        bad.truncate(bad.len() - 32);
        bad[offset] = value;
        append_v2_digest(&mut bad);
        corruptions.push((label, bad));
    }
    for (label, offset, encoded) in [
        ("excess starts", starts_offset, vec![0xa2, 0x02]),
        ("excess pieces", pieces_offset, vec![0x81, 0x80, 0x01]),
        ("overflowing varint", starts_offset, vec![0xff; 5]),
    ] {
        let mut bad = good.clone();
        bad.truncate(bad.len() - 32);
        bad.splice(offset..=offset, encoded);
        append_v2_digest(&mut bad);
        corruptions.push((label, bad));
    }
    corruptions.extend([
        ("incorrect writable x", make_v2(&v1, [1, -63, 0, 15, 319, 15], &[start])),
        ("incorrect writable y", make_v2(&v1, [0, -64, 0, 15, 319, 15], &[start])),
        ("zero starts", make_v2(&v1, area, &[])),
        ("zero pieces", make_v2(&v1, area, &[(0, 0, &[])])),
        ("duplicate owner", make_v2(&v1, area, &[start, start])),
        ("out of radius", make_v2(&v1, area, &[(0, 9, &[touch])])),
        ("extreme owner", make_v2(&v1, area, &[(i32::MIN, 0, &[touch])])),
        ("no intersection", make_v2(&v1, area, &[(0, 0, &[outside])])),
        ("Y disjoint", make_v2(&v1, area, &[(0, 0, &[[0, 320, 0, 15, 320, 15]])])),
        ("inverted piece", make_v2(&v1, area, &[(0, 0, &[[0, 0, 0, 0, -1, 0]])])),
        (
            "out of range piece",
            make_v2(&v1, area, &[(0, 0, &[[0, 0, 0, i32::MAX, 0, 0]])]),
        ),
    ]);
    let env = env();
    let mut world = SnapshotWorld::decode(&good, env).unwrap();
    assert_eq!(world.suffix_from(), 8);
    for (label, bad) in corruptions {
        assert!(
            matches!(
                world.decode_into(&bad, env),
                Err(ExecError::Snapshot(_) | ExecError::StructureReference(_))
            ),
            "{label}"
        );
    }
    let body_offset = good.len() - 32 - (v1.len() - SNAPSHOT_HEADER_LEN);
    for len in SNAPSHOT_HEADER_LEN..body_offset {
        assert!(
            matches!(
                world.decode_into(&good[..len], env),
                Err(ExecError::StructureReference(_))
            ),
            "length {len}"
        );
    }
    world.decode_into(&v1, env).unwrap();
    assert_eq!(world.suffix_from(), 6);
}

#[test]
fn fsn1_v2_accepts_reference_and_piece_limits() {
    let v1 = frame("chunk-12345-0-0.fsn1");
    let touch = [0, -63, 0, 0, -63, 0];
    let many_pieces = vec![touch; 16_384];
    let outside = [[-16, -63, -16, -1, -62, -1]];
    let mut starts = vec![(8, 8, many_pieces.as_slice())];
    for z in (-8..=8).rev() {
        for x in (-8..=8).rev() {
            if (x, z) != (8, 8) {
                starts.push((x, z, outside.as_slice()));
            }
        }
    }
    assert_eq!(starts.len(), 289);
    let v2 = make_v2(&v1, [0, -63, 0, 15, 319, 15], &starts);
    assert_eq!(SnapshotWorld::decode(&v2, env()).unwrap().suffix_from(), 8);
}

#[test]
fn fsn1_v2_only_runs_the_suffix_in_original_feature_order() {
    use super::env::ExecEnv;
    use super::testing::canonical_gfir_bytes;
    use crate::features::ir::FeatureIr;

    let v1 = frame("chunk-20260930-3-2.fsn1");
    let area = [48, -63, 32, 63, 319, 47];
    let inside = [54, -40, 32, 72, -30, 40];
    let outside = [64, -60, 32, 80, -55, 47];
    // Owners and pieces need not be numerically sorted. Java already placed them in vanilla order.
    let v2 = make_v2(&v1, area, &[(11, 10, &[outside]), (-5, -6, &[outside, inside])]);
    let mut kernel = Kernel::new(env());
    let baseline = kernel.run(&v1, Mode::Strict, false).unwrap();
    let rust_suffix = kernel.run(&v2, Mode::Strict, false).unwrap();
    validate_diff(&rust_suffix.diff).unwrap();
    let plan = |out: &super::kernel::JobOutcome, start| {
        out.trace
            .segments
            .iter()
            .filter(|s| s.step >= start)
            .map(|s| (s.step, s.index, s.name.clone()))
            .collect::<Vec<_>>()
    };
    assert!(baseline.trace.segments.iter().any(|s| s.step == 6));
    assert!(baseline.trace.segments.iter().any(|s| s.step == 7));
    assert!(baseline.trace.segments.iter().any(|s| s.step == 8));
    assert_eq!(plan(&rust_suffix, 0), plan(&baseline, 8));
    let world = SnapshotWorld::decode(&v2, env()).unwrap();
    let placement = super::run_chunk(env(), &world, 6, false).unwrap();
    let placement_plan: Vec<_> = placement
        .trace
        .segments
        .into_iter()
        .map(|s| (s.step, s.index, s.name))
        .collect();
    assert_eq!(placement_plan, plan(&baseline, 8));
    assert_eq!(kernel.run(&v1, Mode::Strict, false).unwrap().diff, baseline.diff);

    let mut unsupported = ExecEnv::new(FeatureIr::decode_complete(canonical_gfir_bytes()).unwrap()).unwrap();
    unsupported.retain_feature_types(&[]);
    let mut diagnostic = Kernel::new(&unsupported);
    let missing_v1 = diagnostic.missing_types(&v1).unwrap();
    let missing_v2 = diagnostic.missing_types(&v2).unwrap();
    assert_eq!(missing_v1.values().sum::<usize>(), baseline.ran);
    assert_eq!(missing_v2.values().sum::<usize>(), rust_suffix.ran);
    assert_eq!(diagnostic.missing_types(&v1).unwrap(), missing_v1);
    assert!(matches!(
        diagnostic.run(&v2, Mode::Strict, false),
        Err(ExecError::Unsupported(_))
    ));
}

#[test]
fn implemented_programs_expose_their_type_names() {
    let e = env();
    let mut seen = BTreeSet::new();
    for i in 0..e.ir.programs.nodes.len() {
        if let Some(FeatureSlot::Implemented(f)) = e.feature(i) {
            seen.insert(f.type_name());
            assert!(matches!(
                f,
                Implemented::Ore(_)
                    | Implemented::Disk(_)
                    | Implemented::Spring(_)
                    | Implemented::Wp5(_)
                    | Implemented::Veg(_)
                    | Implemented::Wp6s(_)
            ));
        }
    }
    // The exact set is stable for the current fixture environment and protects registration drift.
    assert_eq!(
        seen,
        [
            "bamboo",
            "block_column",
            "coral_claw",
            "coral_tree",
            "disk",
            "fallen_tree",
            "freeze_top_layer",
            "huge_mushroom",
            "multiface_growth",
            "no_op",
            "ore",
            "overlay",
            "random_boolean_selector",
            "random_selector",
            "root_system",
            "sculk_patch",
            "sequence",
            "simple_block",
            "simple_random_selector",
            "root_system",
            "speleothem",
            "speleothem_cluster",
            "spring_feature",
            "tree",
            "underwater_magma",
            "vegetation_patch",
            "vines",
            "waterlogged_vegetation_patch",
            "weighted_random_selector",
        ]
        .into_iter()
        .collect(),
        "implemented feature type set changed"
    );
    let _: StateId = e.air;
}

struct Xs(u64);

impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn count_nodes(v: &Value) -> usize {
    1 + match v {
        Value::List(items) => items.iter().map(count_nodes).sum(),
        Value::Map(fields) => fields.iter().map(|(_, x)| count_nodes(x)).sum(),
        _ => 0,
    }
}

/// Mutates the `target`-th node (pre-order) of the tree; returns whether it was reached.
fn mutate_nth(v: &mut Value, target: &mut usize, rng: &mut Xs) -> bool {
    if *target == 0 {
        match v {
            Value::I32(n) => {
                const X: [i32; 15] = [
                    i32::MIN,
                    i32::MIN + 1,
                    -1,
                    0,
                    1,
                    2,
                    3,
                    63,
                    64,
                    65,
                    255,
                    256,
                    4096,
                    i32::MAX - 1,
                    i32::MAX,
                ];
                *n = X[rng.below(X.len())];
            }
            Value::F32(f) => {
                const X: [f32; 9] = [
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    -1.0,
                    -0.0,
                    0.0,
                    0.5,
                    1.000_000_1,
                    f32::MAX,
                ];
                *f = X[rng.below(X.len())];
            }
            Value::Bool(b) => *b = !*b,
            Value::Str(s) => {
                const X: [&str; 8] = [
                    "",
                    "minecraft:",
                    "minecraft:air",
                    "minecraft:water",
                    "#minecraft:base_stone_overworld",
                    "minecraft:ore",
                    "minecraft:scattered_ore",
                    "minecraft:disk",
                ];
                *s = X[rng.below(X.len())].to_owned();
            }
            Value::List(items) => match rng.below(3) {
                0 => items.clear(),
                1 => {
                    if let Some(first) = items.first().cloned() {
                        items.push(first);
                    }
                }
                _ => {
                    if !items.is_empty() {
                        items.remove(0);
                    }
                }
            },
            Value::Map(fields) => match rng.below(3) {
                0 => {
                    if !fields.is_empty() {
                        let at = rng.below(fields.len());
                        fields.remove(at);
                    }
                }
                1 => {
                    if let Some(first) = fields.first().cloned() {
                        fields.push(first);
                    }
                }
                _ => fields.push(("size".to_owned(), Value::I32(rng.next() as i32))),
            },
            other => *other = Value::Null,
        }
        return true;
    }
    *target -= 1;
    match v {
        Value::List(items) => items.iter_mut().any(|x| mutate_nth(x, target, rng)),
        Value::Map(fields) => fields.iter_mut().any(|(_, x)| mutate_nth(x, target, rng)),
        _ => false,
    }
}

#[test]
fn mutated_feature_configs_decline_or_run_but_never_panic() {
    let e = env();
    let frame = frame("chunk-987654321-1-1.fsn1");
    let seeds: Vec<Value> = e
        .ir
        .programs
        .nodes
        .iter()
        .filter(|n| n.kind == ProgramKind::Configured)
        .filter(|n| {
            matches!(&n.value, Value::Map(f) if f.iter().any(|(k, v)| k == "type"
                && matches!(v, Value::Str(s) if s == "minecraft:ore" || s == "minecraft:disk" || s == "minecraft:spring_feature")))
        })
        .map(|n| n.value.clone())
        .collect();
    assert!(seeds.len() >= 30, "{}", seeds.len());
    let mut rng = Xs(0x9e37_79b9_7f4a_7c15);
    let origins = [
        BlockPos::new(20, 40, 20),
        BlockPos::new(16, -64, 16),
        BlockPos::new(31, 319, 31),
        BlockPos::new(-16, 0, -16),
        BlockPos::new(47, 64, 47),
        BlockPos::new(100, 64, 100),
        BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        BlockPos::new(20, i32::MIN, 20),
        BlockPos::new(20, i32::MAX, 20),
    ];
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2500);
    let (mut broken, mut implemented, mut ran, mut declined) = (0, 0, 0, 0);
    for i in 0..iterations {
        let mut value = seeds[rng.below(seeds.len())].clone();
        for _ in 0..1 + rng.below(3) {
            let mut target = rng.below(count_nodes(&value));
            mutate_nth(&mut value, &mut target, &mut rng);
        }
        match FeatureSlot::compile(e, &value) {
            FeatureSlot::Implemented(f) => {
                implemented += 1;
                let world = SnapshotWorld::decode(&frame, e).unwrap();
                let ctx = FeatureCtx::new(e, &world, None);
                let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, i as i64);
                match f.place(&ctx, &mut random, origins[rng.below(origins.len())]) {
                    Ok(_) => ran += 1,
                    Err(_) => declined += 1,
                }
                // whatever ran, the diff of the world is still a valid frame
                validate_diff(&world.encode_diff(0).unwrap().0).unwrap();
            }
            FeatureSlot::NotImplemented(_) | FeatureSlot::Broken(_) => broken += 1,
        }
    }
    eprintln!(
        "mutated feature configs: {broken} rejected at compile, {implemented} compiled ({ran} ran, {declined} declined while running), 0 panics"
    );
    assert!(broken > 300 && ran > 300 && declined > 20, "{broken} {ran} {declined}");
}

/// Lower-case hex SHA-256 of a text.
fn sha256_hex(text: &str) -> String {
    use core::fmt::Write;
    let digest = crate::features::sha256::digest_zeroed(text.as_bytes(), 0, 0);
    let mut out = String::new();
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn map(fields: &[(&str, Value)]) -> Value {
    let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    f.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Map(f)
}

fn s(v: &str) -> Value {
    Value::Str(v.to_owned())
}

/// The configuration of `FeaturesSynth263.build`: stone and deepslate replaceables to iron ore and deepslate iron ore.
fn synth_config(kind: &str, size: i32, discard: f32) -> Value {
    let target = |tag: &str, state: &str| {
        map(&[
            (
                "target",
                map(&[("predicate_type", s("minecraft:tag_match")), ("tag", s(tag))]),
            ),
            ("state", s(state)),
        ])
    };
    map(&[
        ("type", s(&format!("minecraft:{kind}"))),
        ("size", Value::I32(size)),
        ("discard_chance_on_air_exposure", Value::F32(discard)),
        (
            "targets",
            Value::List(vec![
                target("minecraft:stone_ore_replaceables", "minecraft:iron_ore"),
                target("minecraft:deepslate_ore_replaceables", "minecraft:deepslate_iron_ore"),
            ]),
        ),
    ])
}

fn spring_audit_config(_e: &super::env::ExecEnv, p: &[&str]) -> Value {
    let valid = Value::List(p[6].split(',').map(s).collect());
    map(&[
        ("type", s("minecraft:spring_feature")),
        ("state", s(&format!("minecraft:{}", p[2]))),
        ("requires_block_below", Value::Bool(p[3] == "1")),
        ("rock_count", Value::I32(p[4].parse().unwrap())),
        ("hole_count", Value::I32(p[5].parse().unwrap())),
        ("valid_blocks", valid),
    ])
}

fn disk_audit_config(_e: &super::env::ExecEnv, p: &[&str]) -> Value {
    let radius = map(&[
        ("type", s("minecraft:uniform")),
        ("min_inclusive", Value::I32(p[2].parse().unwrap())),
        ("max_inclusive", Value::I32(p[3].parse().unwrap())),
    ]);
    let target = map(&[
        ("type", s("minecraft:matching_blocks")),
        ("blocks", Value::List(p[5].split(',').map(s).collect())),
    ]);
    map(&[
        ("type", s("minecraft:disk")),
        ("radius", radius),
        ("half_height", Value::I32(p[4].parse().unwrap())),
        ("target", target),
        ("state_provider", s(p[6])),
    ])
}

#[test]
fn synthetic_ore_cases_match_the_jvm() {
    use super::rng::TracedRandom;
    use super::world::WorldView as _;
    let e = env();
    let expected = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/26.3/features/wp4/synth-ore.txt"
    ))
    .unwrap();
    let mut frames: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let (mut lines, mut placed, mut changed_cases) = (0usize, 0usize, 0usize);
    let mut setblock_lines = 0usize;
    for line in expected.lines() {
        let p: Vec<&str> = line.split(' ').collect();
        if p[1] == "setblock" {
            setblock_lines += 1;
            replay_setblock(&p, frames.entry(p[0].to_owned()).or_insert_with(|| frame(p[0])));
            continue;
        }
        assert_eq!(p.len(), 11, "{line}");
        let bytes = frames.entry(p[0].to_owned()).or_insert_with(|| frame(p[0]));
        let (kind, size, discard): (&str, i32, f32) = (p[1], p[2].parse().unwrap(), p[3].parse().unwrap());
        let seed: i64 = p[4].parse().unwrap();
        let origin = BlockPos::new(p[5].parse().unwrap(), p[6].parse().unwrap(), p[7].parse().unwrap());
        let f = match FeatureSlot::compile(e, &synth_config(kind, size, discard)) {
            FeatureSlot::Implemented(f) => f,
            other => panic!("{kind} {size} {discard}: {other:?}"),
        };
        let world = SnapshotWorld::decode(bytes, e).unwrap();
        let ctx = FeatureCtx::new(e, &world, None);
        let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        let mut random = TracedRandom::new(&mut base, false);
        let result = f.place(&ctx, &mut random, origin).unwrap();
        let draws = random.draws.draws;
        let diff = world.encode_diff(draws as i64).unwrap().0;
        let sha = sha256_hex(&super::diff::canonical_text(&diff).unwrap());
        assert_eq!(
            (result.to_string(), draws.to_string(), sha),
            (p[8].to_owned(), p[9].to_owned(), p[10].to_owned()),
            "{line}"
        );
        lines += 1;
        placed += usize::from(result);
        changed_cases += usize::from(world.non_empty_sections() > 0 && !diff.is_empty());
        let _ = world.min_y();
    }
    assert_eq!((lines, setblock_lines), (1188, 30));
    assert!(placed > 400, "{placed} of {lines} cases placed something");
    assert_eq!(changed_cases, lines);
}

/// The region write sequence of `FeaturesSynth263`: twelve `setBlock` calls around the stale ocean floor height of a column
/// (heightmap raise, scan down, post-process marks, block entity marker, a flag-16 write) and a duplicated fluid tick.
fn replay_setblock(p: &[&str], bytes: &[u8]) {
    use super::world::{TickKind, WorldView as _};
    let e = env();
    let col: (i32, i32) = (p[2].parse().unwrap(), p[3].parse().unwrap());
    let top_expected: i32 = p[4].parse().unwrap();
    let world = SnapshotWorld::decode(bytes, e).unwrap();
    let (cx, cz) = world.chunk();
    let (x, z) = (cx * 16 + col.0, cz * 16 + col.1);
    let top = world.heightmap(super::HM_OCEAN_FLOOR_WG, x, z).unwrap();
    assert_eq!(top, top_expected, "{p:?}: getHeight(OCEAN_FLOOR_WG)");
    let st = |name: &str, props: &[(&str, &str)]| super::testing_wp4::state_with(e, name, props);
    let states = [
        st("minecraft:stone", &[]),
        st("minecraft:water", &[("level", "0")]),
        st(
            "minecraft:oak_leaves",
            &[("distance", "7"), ("persistent", "false"), ("waterlogged", "false")],
        ),
        st("minecraft:brown_mushroom", &[]),
        st("minecraft:soul_sand", &[]),
        st("minecraft:magma_block", &[]),
        st(
            "minecraft:chest",
            &[("facing", "north"), ("type", "single"), ("waterlogged", "false")],
        ),
        e.air,
        e.air,
        e.air,
        st("minecraft:glass", &[]),
        e.air,
    ];
    let dy = [2, 0, -1, 1, 0, -1, -2, 0, 2, -1, 3, 3];
    let flags = [2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 18, 2];
    for i in 0..states.len() {
        world
            .region_set_block(BlockPos::new(x, top + dy[i], z), states[i], flags[i])
            .unwrap();
    }
    for _ in 0..2 {
        world
            .schedule_tick(TickKind::Fluid, 2, BlockPos::new(x, top - 4, z))
            .unwrap();
    }
    let diff = world.encode_diff(0).unwrap().0;
    let sha = sha256_hex(&super::diff::canonical_text(&diff).unwrap());
    assert_eq!(sha, p[5], "setblock sequence {p:?}");
}

#[test]
fn synthetic_audit_cases_match_the_jvm() {
    use super::rng::TracedRandom;
    let e = env();
    let path = std::env::var_os("GAIUS_FEATURES_AUDIT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/26.3/features/wp4/synth-audit.txt")
        });
    let expected = std::fs::read_to_string(path).unwrap();
    let mut frames: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for line in expected.lines() {
        let p: Vec<&str> = line.split(' ').collect();
        let kind = p[1];
        *counts.entry(kind).or_default() += 1;
        let bytes = frames.entry(p[0].to_owned()).or_insert_with(|| frame(p[0]));
        match kind {
            "air" => {
                assert_eq!(p.len(), 8, "{line}");
                let world = SnapshotWorld::decode(bytes, e).unwrap();
                let pos = BlockPos::new(p[2].parse().unwrap(), p[3].parse().unwrap(), p[4].parse().unwrap());
                world.begin_write_trace(true);
                for (dx, flags) in [(0, 2), (1, 18), (2, 19)] {
                    world
                        .region_set_block(BlockPos::new(pos.x + dx, pos.y, pos.z), e.air, flags)
                        .unwrap();
                }
                let trace = world.take_write_trace().unwrap();
                assert_eq!(trace.count.to_string(), p[5], "{line}");
                let hash = format!("{:016x}", trace.hash);
                assert!(hash == p[6] || hash.trim_start_matches('0') == p[6], "{line}: {hash}");
                let diff = world.encode_diff(0).unwrap().0;
                assert_eq!(sha256_hex(&super::diff::canonical_text(&diff).unwrap()), p[7], "{line}");
            }
            "blockticks" => {
                assert_eq!(p.len(), 8, "{line}");
                let world = SnapshotWorld::decode(bytes, e).unwrap();
                let pos = BlockPos::new(p[2].parse().unwrap(), p[3].parse().unwrap(), p[4].parse().unwrap());
                world
                    .schedule_tick(TickKind::Block, p[5].parse().unwrap(), pos)
                    .unwrap();
                world
                    .schedule_tick(
                        TickKind::Block,
                        p[6].parse().unwrap(),
                        BlockPos::new(pos.x + 1, pos.y, pos.z),
                    )
                    .unwrap();
                let diff = world.encode_diff(0).unwrap().0;
                assert_eq!(sha256_hex(&super::diff::canonical_text(&diff).unwrap()), p[7], "{line}");
            }
            "seq" => {
                let world = SnapshotWorld::decode(bytes, e).unwrap();
                let mut declined = false;
                for op in p[3].split(';') {
                    let f: Vec<&str> = op.split('@').collect();
                    let r = if let Some(fluid) = f[0].strip_prefix('T') {
                        let id = if fluid == "lava" { 4 } else { 2 };
                        world.schedule_tick(
                            TickKind::Fluid,
                            id,
                            BlockPos::new(f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap()),
                        )
                    } else {
                        let (name, props) = f[0].split_once('{').unwrap();
                        let props = props.trim_end_matches('}');
                        let parsed: Vec<(&str, &str)> = props
                            .split(',')
                            .filter(|x| !x.is_empty())
                            .map(|x| x.split_once('=').unwrap())
                            .collect();
                        let state = super::testing_wp4::state_with(e, name, &parsed);
                        world
                            .region_set_block(
                                BlockPos::new(f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap()),
                                state,
                                f[4].parse().unwrap(),
                            )
                            .map(|_| ())
                    };
                    if r.is_err() {
                        declined = true;
                        break;
                    }
                }
                if !declined {
                    let diff = world.encode_diff(0).unwrap().0;
                    assert_eq!(sha256_hex(&super::diff::canonical_text(&diff).unwrap()), p[4], "{line}");
                }
            }
            "ore" | "scattered_ore" => {
                let java_exc = p.last() == Some(&"EXC");
                assert!(p.len() == if java_exc { 9 } else { 11 }, "{line}");
                let cfg = synth_config(kind, p[2].parse().unwrap(), p[3].parse().unwrap());
                let f = match FeatureSlot::compile(e, &cfg) {
                    FeatureSlot::Implemented(f) => f,
                    other => panic!("{other:?}"),
                };
                let world = SnapshotWorld::decode(bytes, e).unwrap();
                let ctx = FeatureCtx::new(e, &world, None);
                let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, p[4].parse().unwrap());
                let mut random = TracedRandom::new(&mut base, false);
                match f.place(
                    &ctx,
                    &mut random,
                    BlockPos::new(p[5].parse().unwrap(), p[6].parse().unwrap(), p[7].parse().unwrap()),
                ) {
                    Ok(result) => {
                        let diff = world.encode_diff(random.draws.draws as i64).unwrap().0;
                        assert_eq!(
                            (
                                result.to_string(),
                                random.draws.draws.to_string(),
                                sha256_hex(&super::diff::canonical_text(&diff).unwrap())
                            ),
                            (p[8].to_owned(), p[9].to_owned(), p[10].to_owned()),
                            "{line}"
                        );
                    }
                    Err(_) => assert!(java_exc, "{line}"),
                }
            }
            "spring" => {
                let java_exc = p.last() == Some(&"EXC");
                assert!(p.len() == if java_exc { 12 } else { 14 }, "{line}");
                let cfg = spring_audit_config(e, &p);
                let f = match FeatureSlot::compile(e, &cfg) {
                    FeatureSlot::Implemented(f) => f,
                    other => panic!("{other:?}"),
                };
                let world = SnapshotWorld::decode(bytes, e).unwrap();
                let ctx = FeatureCtx::new(e, &world, None);
                let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, p[7].parse().unwrap());
                let mut random = TracedRandom::new(&mut base, false);
                match f.place(
                    &ctx,
                    &mut random,
                    BlockPos::new(p[8].parse().unwrap(), p[9].parse().unwrap(), p[10].parse().unwrap()),
                ) {
                    Ok(result) => {
                        let diff = world.encode_diff(random.draws.draws as i64).unwrap().0;
                        assert_eq!(
                            (
                                result.to_string(),
                                random.draws.draws.to_string(),
                                sha256_hex(&super::diff::canonical_text(&diff).unwrap())
                            ),
                            (p[11].to_owned(), p[12].to_owned(), p[13].to_owned()),
                            "{line}"
                        );
                    }
                    Err(_) => assert!(java_exc, "{line}"),
                }
            }
            "disk" => {
                let java_exc = p.last() == Some(&"EXC");
                assert!(p.len() == if java_exc { 12 } else { 14 }, "{line}");
                let cfg = disk_audit_config(e, &p);
                let f = match FeatureSlot::compile(e, &cfg) {
                    FeatureSlot::Implemented(f) => f,
                    other => panic!("{other:?}"),
                };
                let world = SnapshotWorld::decode(bytes, e).unwrap();
                let ctx = FeatureCtx::new(e, &world, None);
                let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, p[7].parse().unwrap());
                let mut random = TracedRandom::new(&mut base, false);
                match f.place(
                    &ctx,
                    &mut random,
                    BlockPos::new(p[8].parse().unwrap(), p[9].parse().unwrap(), p[10].parse().unwrap()),
                ) {
                    Ok(result) => {
                        let diff = world.encode_diff(random.draws.draws as i64).unwrap().0;
                        assert_eq!(
                            (
                                result.to_string(),
                                random.draws.draws.to_string(),
                                sha256_hex(&super::diff::canonical_text(&diff).unwrap())
                            ),
                            (p[11].to_owned(), p[12].to_owned(), p[13].to_owned()),
                            "{line}"
                        );
                    }
                    Err(_) => assert!(java_exc, "{line}"),
                }
            }
            other => panic!("unknown synth kind {other}: {line}"),
        }
    }
    assert_eq!(counts.get("air"), Some(&3));
    assert_eq!(counts.get("blockticks"), Some(&3));
    assert!(counts.get("spring").copied().unwrap_or(0) > 100);
    assert!(counts.get("disk").copied().unwrap_or(0) > 100);
    assert!(counts.get("seq").copied().unwrap_or(0) > 50);
}
