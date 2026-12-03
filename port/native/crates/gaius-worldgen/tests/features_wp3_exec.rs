//! WP3 placement execution against the committed real fixtures: the baked GFIR image, three FSN1 frames dumped by
//! the HotSpot placement probe and the probe's own traces of those chunks (decoration steps >= 6, every single
//! `R`/`A` event). Regenerate with `port/native/golden/features/wp3/run-placement.sh`.

use std::path::PathBuf;
use std::sync::OnceLock;

use gaius_worldgen::features::exec::world::WorldView;
use gaius_worldgen::features::exec::{run_chunk, ExecEnv, SnapshotWorld, Trace};
use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::pos::BlockPos;

const FRAMES: [(i64, i32, i32); 3] = [(987_654_321, 1, 1), (12_345, 0, 0), (20_260_930, 3, 2)];

fn dir() -> PathBuf {
    match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
        Some(d) => PathBuf::from(d).join("wp3"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp3"),
    }
}

fn env() -> &'static ExecEnv {
    static ENV: OnceLock<ExecEnv> = OnceLock::new();
    ENV.get_or_init(|| {
        let bytes = std::fs::read(dir().join("gfir-26.3.bin")).expect("gfir fixture");
        gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&bytes, "WP3 execution fixture");
        ExecEnv::new(FeatureIr::decode_complete(&bytes).expect("gfir")).expect("env")
    })
}

fn frame(seed: i64, x: i32, z: i32) -> Vec<u8> {
    std::fs::read(dir().join(format!("chunk-{seed}-{x}-{z}.fsn1"))).expect("frame fixture")
}

#[test]
fn every_placed_program_of_the_real_image_compiles() {
    let e = env();
    let failed = e.uncompiled();
    assert!(failed.is_empty(), "uncompiled placed programs: {failed:?}");
    assert_eq!(e.ir.programs.placed_count(), e.ir.metadata.placed_count as usize);
    assert!(e.ir.programs.placed_count() > 200);
    // every type the image reaches in the placement families is registered as executable
    use gaius_worldgen::features::coverage::{is_execution_supported, TypeKind};
    for t in &e.ir.reachable_types {
        if matches!(t.kind, TypeKind::Placement | TypeKind::BlockPredicate) {
            assert!(is_execution_supported(t.kind, &t.name), "{t:?}");
        }
    }
}

#[test]
fn real_frames_decode_with_the_expected_geometry() {
    let e = env();
    for (seed, cx, cz) in FRAMES {
        let w = SnapshotWorld::decode(&frame(seed, cx, cz), e).expect("decode");
        assert_eq!(
            (w.chunk(), w.min_y(), w.height(), w.sea_level()),
            ((cx, cz), -64, 384, 63)
        );
        assert_eq!(w.seed(), seed);
        // the nine chunks are readable, one block beyond is not
        for (x, z) in [(cx * 16 - 16, cz * 16 - 16), (cx * 16 + 31, cz * 16 + 31)] {
            assert!(w.state_id(BlockPos::new(x, 64, z)).is_ok());
        }
        assert!(w.state_id(BlockPos::new(cx * 16 - 17, 64, cz * 16)).is_err());
        assert!(w.state_id(BlockPos::new(cx * 16, 64, cz * 16 + 32)).is_err());
        // void air outside the build height
        assert_eq!(w.state_id(BlockPos::new(cx * 16, -65, cz * 16)), Ok(e.void_air));
        assert_eq!(w.state_id(BlockPos::new(cx * 16, 400, cz * 16)), Ok(e.void_air));
    }
}

#[test]
fn stored_heightmaps_agree_with_the_blocks_for_the_live_types() {
    // WORLD_SURFACE, OCEAN_FLOOR and the two MOTION_BLOCKING maps are kept up to date by vanilla; the *_WG maps are
    // stale on purpose and must be returned as stored. The block predicates (baked tags) must reproduce the live ones.
    let e = env();
    let (mut checked, mut wg_differs) = (0u32, 0u32);
    for (seed, cx, cz) in FRAMES {
        let w = SnapshotWorld::decode(&frame(seed, cx, cz), e).unwrap();
        for dz in 0..48 {
            for dx in 0..48 {
                let (x, z) = (cx * 16 - 16 + dx, cz * 16 - 16 + dz);
                for kind in [1u8, 3, 4, 5] {
                    assert_eq!(
                        w.heightmap(kind, x, z).unwrap(),
                        w.recompute_heightmap(kind, x, z).unwrap(),
                        "seed {seed} kind {kind} column {x},{z}"
                    );
                    checked += 1;
                }
                for kind in [0u8, 2] {
                    wg_differs +=
                        u32::from(w.heightmap(kind, x, z).unwrap() != w.recompute_heightmap(kind, x, z).unwrap());
                }
            }
        }
    }
    eprintln!("checked {checked} live-map columns; {wg_differs} stale *_WG columns differ from a recompute");
    assert_eq!(checked, 3 * 48 * 48 * 4);
}

/// Every placed feature of the chunk, in order, with the exact draw count/hash, application count/hash and every
/// single `R`/`A` event, equals what the JVM probe recorded.
#[test]
fn pipeline_matches_the_jvm_probe_on_the_fixture_frames() {
    let e = env();
    let mut applications = 0;
    for (seed, cx, cz) in FRAMES {
        let w = SnapshotWorld::decode(&frame(seed, cx, cz), e).unwrap();
        let run = run_chunk(e, &w, 6, true).expect("run");
        applications += run.stats.applications;
        let text = Trace {
            chunks: vec![run.trace],
        }
        .to_text(|_, _| true);
        let want = std::fs::read_to_string(dir().join(format!("expected-{seed}-{cx}-{cz}.trace"))).unwrap();
        if text != want {
            let first = text
                .lines()
                .zip(want.lines())
                .enumerate()
                .find(|(_, (a, b))| a != b)
                .map(|(i, (a, b))| format!("line {i}: rust `{a}` vs jvm `{b}`"))
                .unwrap_or_else(|| format!("length {} vs {}", text.lines().count(), want.lines().count()));
            panic!("seed {seed} chunk {cx},{cz}: {first}");
        }
    }
    assert!(
        applications > 1500,
        "the fixtures must exercise real placements, got {applications}"
    );
}

/// Deterministic truncation and bit-flip loop over the real frames: every outcome is an `Err` or a valid decode,
/// never a panic, and nothing allocates without bound.
#[test]
fn damaged_frames_never_panic() {
    let e = env();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let (mut errs, mut oks) = (0u32, 0u32);
    for (seed, cx, cz) in FRAMES {
        let bytes = frame(seed, cx, cz);
        // truncations: every byte of the header region, then a spread over the rest
        let mut cuts: Vec<usize> = (0..80).collect();
        cuts.extend((0..120).map(|_| (next() % bytes.len() as u64) as usize));
        cuts.push(bytes.len() - 1);
        for cut in cuts {
            assert!(
                SnapshotWorld::decode(&bytes[..cut], e).is_err(),
                "a truncated frame must not decode (cut {cut})"
            );
            errs += 1;
        }
        // bit flips: header bits exhaustively, then random positions
        let mut flips: Vec<(usize, u8)> = (0..24).flat_map(|i| (0..8).map(move |b| (i, b))).collect();
        flips.extend((0..250).map(|_| ((next() % bytes.len() as u64) as usize, (next() % 8) as u8)));
        for (i, bit) in flips {
            let mut damaged = bytes.clone();
            damaged[i] ^= 1 << bit;
            match SnapshotWorld::decode(&damaged, e) {
                Ok(_) => oks += 1,
                Err(_) => errs += 1,
            }
        }
        // appended garbage is rejected
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(SnapshotWorld::decode(&longer, e).is_err());
    }
    eprintln!("damaged frames: {errs} errors, {oks} still-valid decodes, 0 panics");
    assert!(errs > 800);
}

// ------------------------------------------------------------------------------------------------------------
// input hardening: mutated configs
// ------------------------------------------------------------------------------------------------------------

use gaius_noise::random::RandomKind;
use gaius_worldgen::features::exec::placement::{compile_placed, PlacementContext};
use gaius_worldgen::features::exec::{FeaturePlacer, TracedRandom};
use gaius_worldgen::features::random::WorldgenRandom;
use gaius_worldgen::features::value::Value;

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

fn count(v: &Value) -> usize {
    1 + match v {
        Value::Map(m) => m.iter().map(|(_, x)| count(x)).sum(),
        Value::List(l) => l.iter().map(count).sum(),
        _ => 0,
    }
}

/// Mutates the `index`-th node (pre-order) in place.
fn mutate_at(v: &mut Value, index: &mut usize, rng: &mut Xs) -> bool {
    if *index == 0 {
        mutate_node(v, rng);
        return true;
    }
    *index -= 1;
    match v {
        Value::Map(m) => m.iter_mut().any(|(_, x)| mutate_at(x, index, rng)),
        Value::List(l) => l.iter_mut().any(|x| mutate_at(x, index, rng)),
        _ => false,
    }
}

fn mutate_node(target: &mut Value, rng: &mut Xs) {
    let extremes_i = [i32::MIN, i32::MAX, 0, -1, 1, 4096, 4097, 16, 17, -17, 1 << 30];
    match target {
        Value::I32(n) => *n = extremes_i[rng.below(extremes_i.len())],
        Value::F32(n) => *n = [f32::NAN, f32::INFINITY, -1.0, 2.0, 0.0, 1e30][rng.below(6)],
        Value::F64(n) => *n = [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e300, 1e-300][rng.below(6)],
        Value::Bool(b) => *b = !*b,
        Value::Str(s) => {
            *s = [
                "minecraft:uniform",
                "minecraft:count",
                "minecraft:nothing",
                "",
                "#minecraft:air",
                "up",
                "sideways",
                "MOTION_BLOCKING",
            ][rng.below(8)]
            .to_owned()
        }
        Value::List(l) => match rng.below(3) {
            0 => l.clear(),
            1 => {
                let dup = l.clone();
                l.extend(dup);
            }
            _ => {
                if !l.is_empty() {
                    l.remove(rng.below(l.len()));
                }
            }
        },
        Value::Map(m) => {
            if !m.is_empty() && rng.below(2) == 0 {
                m.remove(rng.below(m.len()));
            } else {
                m.push(("type".to_owned(), Value::Str("minecraft:count".to_owned())));
            }
        }
        Value::Null | Value::I64(_) => *target = Value::I32(7),
    }
}

fn mutate(v: &mut Value, rng: &mut Xs) {
    let mut index = rng.below(count(v));
    mutate_at(v, &mut index, rng);
}

#[test]
fn mutated_configs_decline_or_run_but_never_panic() {
    let e = env();
    let w = SnapshotWorld::decode(&frame(987_654_321, 1, 1), e).unwrap();
    let placed: Vec<usize> = e.ir.programs.placed_indices().collect();
    let mut rng = Xs(0x1234_5678_9abc_def1);
    let (mut compiled, mut declined_compile, mut ran, mut declined_run) = (0u32, 0u32, 0u32, 0u32);
    let iterations: u32 = std::env::var("GAIUS_FEATURES_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6000);
    let origins = [
        BlockPos::new(16, -64, 16),
        BlockPos::new(31, 300, 31),
        BlockPos::new(-16, 0, -16),
        BlockPos::new(100, 64, 100),
        BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        BlockPos::new(20, i32::MIN, 20),
    ];
    for i in 0..iterations {
        let program = placed[rng.below(placed.len())];
        let mut value = e.ir.programs.nodes[program].value.clone();
        for _ in 0..1 + rng.below(3) {
            mutate(&mut value, &mut rng);
        }
        match compile_placed(e, &value) {
            Err(_) => declined_compile += 1,
            Ok(prog) => {
                compiled += 1;
                let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, i64::from(i));
                let mut r = TracedRandom::new(&mut base, false);
                let ctx = PlacementContext::new(e, &w, Some(program));
                let origin = origins[rng.below(origins.len())];
                match FeaturePlacer::place(&ctx, &mut r, &prog, origin, &mut |_, _| Ok(false)) {
                    Ok(_) => ran += 1,
                    Err(_) => declined_run += 1,
                }
            }
        }
    }
    eprintln!("mutated configs: {declined_compile} declined at compile, {compiled} compiled ({ran} ran, {declined_run} declined while running), 0 panics");
    assert!(declined_compile > 500 && ran > 500);
}
