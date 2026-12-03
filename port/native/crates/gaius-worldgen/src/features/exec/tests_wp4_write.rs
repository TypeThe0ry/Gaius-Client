//! WP4 tests of the write path of the world and of the `FDF1` diff encoder. Each semantic has a named test that a
//! named mutation hook (`GAIUS_FEATURES_MUTANT`, cargo feature `mutate`) breaks; see `golden/features/wp4/mutation-loop.sh`.

use super::diff::validate_diff;
use super::testing::{env, state_of};
use super::testing_wp4::{flat, parse_diff, state_with, unpack_map, ParsedSection};
use super::world::{SnapshotWorld, TickKind, WorldView};
use super::ExecError;
use crate::features::pos::BlockPos;

fn p(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

const FINAL_MAPS: [u8; 4] = [1, 3, 4, 5];
const WG_MAPS: [u8; 2] = [0, 2];

fn heights(w: &SnapshotWorld, x: i32, z: i32) -> [i32; 6] {
    let mut out = [0; 6];
    for (kind, slot) in out.iter_mut().enumerate() {
        *slot = w.heightmap(kind as u8, x, z).unwrap();
    }
    out
}

#[test]
fn section_path_writes_leave_heightmaps_and_marks_alone() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let stone = state_of(e, "minecraft:stone");
    assert_eq!(w.section_set_state(p(4, 70, 4), stone).unwrap(), e.air);
    assert_eq!(w.state_id(p(4, 70, 4)).unwrap(), stone);
    assert_eq!(
        heights(&w, 4, 4),
        [64; 6],
        "OreFeature's direct section write must not touch any heightmap"
    );
    let (bytes, stats) = w.encode_diff(0).unwrap();
    let d = parse_diff(&bytes);
    assert!(d
        .chunks
        .iter()
        .all(|c| c.maps.is_empty() && c.post.is_empty() && c.be.is_empty()));
    assert_eq!(stats.voxels, 1);
}

#[test]
fn region_write_updates_the_final_heightmaps_but_not_the_wg_ones() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    assert!(w
        .region_set_block(p(4, 70, 4), state_of(e, "minecraft:stone"), 2)
        .unwrap());
    for k in FINAL_MAPS {
        assert_eq!(w.heightmap(k, 4, 4).unwrap(), 71, "map {k}");
    }
    for k in WG_MAPS {
        assert_eq!(w.heightmap(k, 4, 4).unwrap(), 64, "the *_WG map {k} is stale by design");
    }
    assert_eq!(heights(&w, 5, 4), [64; 6]);
    // the per-type predicates: water counts for world surface and the two motion blocking maps, not for the ocean floor
    assert!(w
        .region_set_block(p(8, 70, 8), state_of(e, "minecraft:water"), 2)
        .unwrap());
    assert_eq!([1, 3, 4, 5].map(|k| w.heightmap(k, 8, 8).unwrap()), [71, 64, 71, 71]);
}

#[test]
fn region_write_removing_the_top_block_scans_down_to_the_next_opaque_block() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let air = e.air;
    assert!(w.region_set_block(p(4, 63, 4), air, 2).unwrap());
    for k in FINAL_MAPS {
        assert_eq!(
            w.heightmap(k, 4, 4).unwrap(),
            63,
            "map {k} after removing the top block"
        );
    }
    // two below the surface nothing changes
    assert!(w.region_set_block(p(4, 61, 4), air, 2).unwrap());
    assert_eq!(w.heightmap(1, 4, 4).unwrap(), 63);
    // removing the new top block scans past the hole at 61 down to 60
    assert!(w.region_set_block(p(4, 62, 4), air, 2).unwrap());
    for k in FINAL_MAPS {
        assert_eq!(w.heightmap(k, 4, 4).unwrap(), 61, "map {k} after the second removal");
    }
    for k in WG_MAPS {
        assert_eq!(w.heightmap(k, 4, 4).unwrap(), 64);
    }
}

#[test]
fn heightmap_update_set_follows_the_persisted_status() {
    let e = env();
    let mut w = flat(e, "minecraft:stone", 63);
    w.set_chunk_status(4, 3); // biomes: heightmapsAfter is the two worldgen maps
    assert!(w
        .region_set_block(p(4, 70, 4), state_of(e, "minecraft:stone"), 2)
        .unwrap());
    for k in WG_MAPS {
        assert_eq!(w.heightmap(k, 4, 4).unwrap(), 71, "map {k}");
    }
    for k in FINAL_MAPS {
        assert_eq!(w.heightmap(k, 4, 4).unwrap(), 64, "map {k}");
    }
}

#[test]
fn an_absent_heightmap_is_primed_after_the_write_and_carried_by_the_diff() {
    let e = env();
    let mut w = flat(e, "minecraft:stone", 63);
    w.clear_heightmap(4, 3);
    assert!(w
        .region_set_block(p(4, 70, 4), state_of(e, "minecraft:stone"), 2)
        .unwrap());
    let (bytes, stats) = w.encode_diff(0).unwrap();
    assert_eq!(stats.primed, 1);
    let center = &parse_diff(&bytes).chunks[4];
    let kinds: Vec<usize> = center.maps.iter().map(|(t, _)| *t).collect();
    assert_eq!(
        kinds,
        vec![1, 3, 4, 5],
        "changed final maps plus the primed one, in ordinal order"
    );
    let primed = unpack_map(&center.maps[1].1, -64, 384);
    assert_eq!(
        primed[4 * 16 + 4],
        71,
        "the primed map sees the block that was just written"
    );
    assert_eq!(primed.iter().filter(|&&v| v == 64).count(), 255);
}

#[test]
fn plain_air_into_an_empty_section_is_ignored_but_traced_once() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    w.begin_write_trace(true);
    assert!(w.region_set_block(p(4, 100, 4), e.air, 2).unwrap());
    let t = w.take_write_trace().unwrap();
    assert_eq!(t.count, 1, "only the region event, no section write");
    let (bytes, stats) = w.encode_diff(0).unwrap();
    assert_eq!(stats.spurious, 0, "the section was never touched");
    assert!(parse_diff(&bytes).chunks.iter().all(|c| c.sections.is_empty()));
    // cave air is another block: it is written, the section still holds only air
    let cave = state_of(e, "minecraft:cave_air");
    w.begin_write_trace(false);
    assert!(w.region_set_block(p(4, 100, 4), cave, 2).unwrap());
    assert_eq!(
        w.take_write_trace().unwrap().count,
        2,
        "section write plus region event"
    );
}

#[test]
fn direct_section_reads_see_raw_voxels_of_an_empty_section() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let cave = state_of(e, "minecraft:cave_air");
    assert!(w.region_set_block(p(4, 100, 4), cave, 2).unwrap());
    assert_eq!(
        w.state_id(p(4, 100, 4)).unwrap(),
        e.air,
        "the region reads plain air from a section with only air"
    );
    assert_eq!(
        w.section_state(p(4, 100, 4)).unwrap(),
        cave,
        "BulkSectionAccess reads the voxel"
    );
}

#[test]
fn region_write_logs_block_entity_marker_and_removal_with_the_vanilla_nbt() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let chest = state_of(e, "minecraft:chest");
    assert!(w.region_set_block(p(1, 2, 3), chest, 2).unwrap());
    assert!(w.region_set_block(p(0, 0, 0), chest, 2).unwrap());
    assert!(w
        .region_set_block(p(1, 2, 3), state_of(e, "minecraft:stone"), 2)
        .unwrap());
    let (bytes, _) = w.encode_diff(0).unwrap();
    let ops = &parse_diff(&bytes).chunks[4].be;
    assert_eq!(
        ops.iter().map(|o| o.0).collect::<Vec<_>>(),
        vec![0, 0, 2],
        "call order: set, set, remove"
    );
    let golden = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/26.3/features/wp4/state-flags.txt"
    ))
    .unwrap();
    let nbt_of = |x: i32, y: i32, z: i32| -> Vec<u8> {
        let line = golden
            .lines()
            .find(|l| l.starts_with(&format!("N {x} {y} {z} ")))
            .unwrap_or_else(|| panic!("no golden NBT for {x} {y} {z}"));
        let hex = line.rsplit(' ').next().unwrap();
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    };
    assert_eq!(
        ops[0].2,
        nbt_of(1, 2, 3),
        "the dummy marker bytes equal NbtIo.write of the vanilla tag"
    );
    assert_eq!(ops[1].2, nbt_of(0, 0, 0));
}

#[test]
fn post_processing_marks_follow_the_block_and_the_no_post_process_flag() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    assert!(w
        .region_set_block(p(4, 64, 4), state_of(e, "minecraft:brown_mushroom"), 2)
        .unwrap());
    assert!(w
        .region_set_block(p(6, 64, 6), state_of(e, "minecraft:soul_sand"), 2)
        .unwrap());
    assert!(w
        .region_set_block(p(8, 64, 8), state_of(e, "minecraft:red_mushroom"), 2 | 16)
        .unwrap());
    assert!(w
        .region_set_block(p(9, 64, 9), state_of(e, "minecraft:dirt"), 2)
        .unwrap());
    let (bytes, _) = w.encode_diff(0).unwrap();
    assert_eq!(parse_diff(&bytes).chunks[4].post, vec![p(4, 64, 4), p(6, 65, 6)]);
}

#[test]
fn scheduled_ticks_ignore_duplicates_of_the_frame_and_of_earlier_ticks() {
    let e = env();
    let mut w = flat(e, "minecraft:stone", 63);
    w.add_existing_tick(TickKind::Fluid, 2, p(3, 60, 3));
    w.schedule_tick(TickKind::Fluid, 2, p(3, 60, 3)).unwrap(); // already in the frame
    w.schedule_tick(TickKind::Fluid, 2, p(5, 60, 5)).unwrap();
    w.schedule_tick(TickKind::Fluid, 2, p(5, 60, 5)).unwrap(); // twice
    w.schedule_tick(TickKind::Fluid, 4, p(5, 60, 5)).unwrap(); // another type
    w.schedule_tick(TickKind::Block, 2, p(3, 60, 3)).unwrap(); // the block list is separate
    w.schedule_tick(TickKind::Block, 7, p(6, 61, 6)).unwrap();
    w.schedule_tick(TickKind::Fluid, 2, p(20, 60, 5)).unwrap(); // the chunk to the east
    let (bytes, stats) = w.encode_diff(0).unwrap();
    let d = parse_diff(&bytes);
    assert_eq!(
        d.chunks[4].fluid_ticks,
        vec![(2, p(5, 60, 5), 3), (4, p(5, 60, 5), 3)],
        "append order, normal priority"
    );
    assert_eq!(
        d.chunks[4].block_ticks,
        vec![(2, p(3, 60, 3), 3), (7, p(6, 61, 6), 3)],
        "append order"
    );
    assert_eq!(d.chunks[5].fluid_ticks, vec![(2, p(20, 60, 5), 3)]);
    assert_eq!((stats.block_ticks, stats.fluid_ticks), (2, 3));
    assert!(matches!(
        w.schedule_tick(TickKind::Fluid, 2, p(100, 60, 5)),
        Err(ExecError::Outside(_))
    ));
}

#[test]
fn writes_that_the_kernel_does_not_model_decline_and_far_writes_are_refused() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    assert!(matches!(
        w.region_set_block(p(4, 70, 4), state_of(e, "minecraft:barrel"), 2),
        Err(ExecError::Unsupported(_))
    ));
    assert!(matches!(
        w.region_set_block(p(4, 400, 4), state_of(e, "minecraft:stone"), 2),
        Err(ExecError::Unsupported(_))
    ));
    assert_eq!(
        w.region_set_block(p(100, 70, 4), state_of(e, "minecraft:stone"), 2),
        Ok(false)
    );
    assert!(!w.can_write(p(100, 70, 4)) && w.can_write(p(31, 70, 31)) && !w.can_write(p(32, 70, 0)));
    assert!(matches!(w.section_state(p(100, 70, 4)), Err(ExecError::Outside(_))));
    assert_eq!(
        w.section_state(p(100, 500, 4)),
        Ok(e.air),
        "above the sections BulkSectionAccess answers air before it looks at the chunk"
    );
}

#[test]
fn replacing_an_existing_poi_block_with_non_poi_declines() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let bed = state_of(e, "minecraft:white_bed");
    let stone = state_of(e, "minecraft:stone");
    // A direct section write can establish the old state without invoking the
    // region write guard; replacing it must still decline because the old
    // state participates in the POI update.
    w.section_set_state(p(4, 70, 4), bed).unwrap();
    assert!(matches!(
        w.region_set_block(p(4, 70, 4), stone, 2),
        Err(ExecError::Unsupported(_))
    ));
}

#[test]
fn write_trace_counts_the_section_write_and_the_region_event_like_the_jvm_trace() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let stone = state_of(e, "minecraft:stone");
    w.begin_write_trace(true);
    w.set_clock(7);
    w.region_set_block(p(4, 70, 4), stone, 2).unwrap();
    w.section_set_state(p(5, 70, 4), stone).unwrap();
    let t = w.take_write_trace().unwrap();
    let ev = t.events.unwrap();
    assert_eq!(t.count, 3);
    assert_eq!(
        ev.iter().map(|x| (x.pos, x.flags, x.at_draw)).collect::<Vec<_>>(),
        vec![(p(4, 70, 4), 0, 7), (p(4, 70, 4), 0x1002, 7), (p(5, 70, 4), 0, 7)]
    );
    // FeaturesTrace263.write: h = (h ^ (((x * 31 + y) * 31 + z) * 0x9e3779b97f4a7c15) ^ state) * 0x100000001b3
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (x, y, z) in [(4i64, 70i64, 4i64), (4, 70, 4), (5, 70, 4)] {
        let mixed = ((x * 31 + y) * 31 + z) as u64;
        h = (h ^ mixed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(stone)).wrapping_mul(0x100_0000_01b3);
    }
    assert_eq!(t.hash, h);
}

#[test]
fn diff_lists_changed_sections_and_voxels_in_ascending_order() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let stone = state_of(e, "minecraft:stone");
    for pos in [p(9, 70, 3), p(2, 70, 3), p(2, 66, 12)] {
        w.section_set_state(pos, stone).unwrap();
    }
    w.section_set_state(p(5, 100, 5), stone).unwrap();
    w.section_set_state(p(5, -10, 5), state_of(e, "minecraft:dirt"))
        .unwrap();
    let (bytes, stats) = w.encode_diff(77).unwrap();
    assert_eq!(validate_diff(&bytes).unwrap().rng_draws, 77);
    assert_eq!(stats.changed_sections, 3);
    let center = &parse_diff(&bytes).chunks[4];
    // section index = (y + 64) / 16; the voxel is y << 8 | z << 4 | x of the local coordinates
    assert_eq!(center.sections.iter().map(|s| s.0).collect::<Vec<_>>(), vec![3, 8, 10]);
    match &center.sections[1].1 {
        ParsedSection::Voxels(v) => {
            let want: Vec<(u16, u16)> = vec![
                (2 << 8 | 12 << 4 | 2, stone),
                (6 << 8 | 3 << 4 | 2, stone),
                (6 << 8 | 3 << 4 | 9, stone),
            ];
            assert_eq!(*v, want);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn diff_sends_whole_sections_from_256_changed_voxels() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    let stone = state_of(e, "minecraft:stone");
    let water = state_of(e, "minecraft:water");
    // section 10 (y 96..111) is empty air: 255 changed voxels stay a list,
    // while both 256 and 257 changed voxels use the whole-section container.
    for i in 0..255 {
        w.section_set_state(p(i & 15, 96 + (i >> 8), (i >> 4) & 15), stone)
            .unwrap();
    }
    let (list, _) = w.encode_diff(0).unwrap();
    match &parse_diff(&list).chunks[4].sections[0].1 {
        ParsedSection::Voxels(v) => assert_eq!(v.len(), 255),
        other => panic!("{other:?}"),
    }
    w.section_set_state(p(15, 97, 15), water).unwrap();
    let (bytes, stats) = w.encode_diff(0).unwrap();
    assert_eq!(stats.whole_sections, 1);
    match &parse_diff(&bytes).chunks[4].sections[0].1 {
        ParsedSection::Whole(states) => {
            for (i, &s) in states.iter().enumerate() {
                let (x, y, z) = ((i & 15) as i32, 96 + (i >> 8) as i32, ((i >> 4) & 15) as i32);
                assert_eq!(s, w.section_state(p(x, y, z)).unwrap(), "voxel {i} of the container");
            }
        }
        other => panic!("{other:?}"),
    }
    w.section_set_state(p(0, 97, 0), water).unwrap();
    let (bytes, stats) = w.encode_diff(0).unwrap();
    assert_eq!(stats.whole_sections, 1);
    assert!(matches!(
        &parse_diff(&bytes).chunks[4].sections[0].1,
        ParsedSection::Whole(states) if states.len() == 4096
    ));
}

#[test]
fn diff_skips_sections_written_without_a_net_change() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    assert!(w
        .region_set_block(p(4, 63, 4), state_of(e, "minecraft:stone"), 2)
        .unwrap());
    let (bytes, stats) = w.encode_diff(0).unwrap();
    assert_eq!(stats.spurious, 1);
    assert!(parse_diff(&bytes)
        .chunks
        .iter()
        .all(|c| c.sections.is_empty() && c.maps.is_empty()));
}

#[test]
fn diff_carries_only_the_heightmaps_that_changed() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    w.region_set_block(p(4, 70, 4), state_of(e, "minecraft:stone"), 2)
        .unwrap();
    // a read of a stored map does not make it part of the diff; a write that leaves it unchanged does not either
    w.region_set_block(p(4, 61, 4), state_of(e, "minecraft:dirt"), 2)
        .unwrap();
    let (bytes, stats) = w.encode_diff(0).unwrap();
    let d = parse_diff(&bytes);
    assert_eq!(
        d.chunks[4].maps.iter().map(|m| m.0).collect::<Vec<_>>(),
        vec![1, 3, 4, 5]
    );
    assert!(d.chunks.iter().enumerate().all(|(i, c)| i == 4 || c.maps.is_empty()));
    assert_eq!((stats.heightmaps, stats.primed), (4, 0));
    let first = unpack_map(&d.chunks[4].maps[0].1, -64, 384);
    assert_eq!(first[4 * 16 + 4], 71);
}

#[test]
fn diff_validator_accepts_the_frame_and_rejects_every_damage() {
    let e = env();
    let w = flat(e, "minecraft:stone", 63);
    w.region_set_block(p(4, 70, 4), state_of(e, "minecraft:stone"), 2)
        .unwrap();
    w.schedule_tick(TickKind::Fluid, 2, p(5, 60, 5)).unwrap();
    let (bytes, _) = w.encode_diff(5).unwrap();
    let s = validate_diff(&bytes).unwrap();
    assert_eq!(
        (s.cx, s.cz, s.sections, s.voxels, s.heightmaps, s.fluid_ticks),
        (0, 0, 1, 1, 4, 1)
    );
    for cut in 0..bytes.len() {
        assert!(validate_diff(&bytes[..cut]).is_err(), "prefix of {cut} bytes");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(validate_diff(&longer).is_err());
    let mut wrong = bytes.clone();
    wrong[0] ^= 1;
    assert!(validate_diff(&wrong).is_err());
}

#[test]
fn state_with_resolves_properties_of_the_image() {
    let e = env();
    let water = state_with(e, "minecraft:water", &[("level", "0")]);
    assert_eq!(
        e.default_state(e.block_index("minecraft:water").unwrap()).unwrap(),
        water
    );
}

#[test]
fn heightmap_words_follow_the_world_height_of_the_frame() {
    let e = env();
    for (min_y, height) in [(0, 256), (-32, 128), (-64, 384), (0, 16)] {
        let mut w = SnapshotWorld::filled(e, (0, 0), (min_y, height, 63), e.air, 0, 1).unwrap();
        for chunk in 0..9 {
            for kind in 0..6u8 {
                w.set_heightmap(chunk, kind, vec![min_y; 256]).unwrap();
            }
        }
        let top = min_y + height - 1;
        // the highest block of the world: the stored value is `height`, the largest the bit width has to hold
        assert!(w
            .region_set_block(p(4, top, 4), state_of(e, "minecraft:stone"), 2)
            .unwrap());
        let (bytes, _) = w.encode_diff(0).unwrap();
        let center = &parse_diff(&bytes).chunks[4];
        let map = unpack_map(&center.maps[0].1, min_y, height);
        assert_eq!(map[4 * 16 + 4], top + 1, "world {min_y}..{} ", min_y + height);
        assert_eq!(map.iter().filter(|&&v| v == min_y).count(), 255);
        let bits = (32 - (height as u32).leading_zeros()) as usize;
        assert_eq!(
            center.maps[0].1.len(),
            256usize.div_ceil(64 / bits),
            "Mth.ceillog2(height + 1) bits per column"
        );
    }
}
