//! WP6S tests of the sculk package: the facts the JVM golden pins, the configuration and registration rules, and the
//! replay of the synthetic vanilla cases (`FeaturesSynthSculk263`) on committed deep dark frames.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use gaius_noise::random::RandomKind;

use super::feature::{FeatureCtx, FeatureSlot, Implemented};
use super::rng::TracedRandom;
use super::sculk::{register_wp6s, SculkPatchCfg};
use super::sculk_ids::SculkIds;
use super::sculk_spread::{
    ADDITIONAL_DECAY_RATE, CHARGE_DECAY_RATE, GROWTH_SPAWN_COST, MAX_CURSOR_DISTANCE, NON_CORNER_NEIGHBOURS,
    NO_GROWTH_RADIUS,
};
use super::testing::env;
use super::world::{SnapshotWorld, WorldView as _};
use super::ExecError;
use crate::features::pos::BlockPos;
use crate::features::random::WorldgenRandom;
use crate::features::value::Value;

pub(crate) fn wp6s_dir() -> PathBuf {
    match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
        Some(dir) => PathBuf::from(dir).join("wp6s"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp6s"),
    }
}

pub(crate) fn map(fields: &[(&str, Value)]) -> Value {
    let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    f.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Map(f)
}

pub(crate) fn s(v: &str) -> Value {
    Value::Str(v.to_owned())
}

pub(crate) fn patch_value(charge: i32, amount: i32, attempts: i32, growth: i32, spread: i32) -> Value {
    map(&[
        ("type", s("minecraft:sculk_patch")),
        ("charge_count", Value::I32(charge)),
        ("amount_per_charge", Value::I32(amount)),
        ("spread_attempts", Value::I32(attempts)),
        ("growth_rounds", Value::I32(growth)),
        ("spread_rounds", Value::I32(spread)),
    ])
}

/// Lower-case hex SHA-256 of a text.
pub(crate) fn sha256_hex(text: &str) -> String {
    use core::fmt::Write;
    let digest = crate::features::sha256::digest_zeroed(text.as_bytes(), 0, 0);
    let mut out = String::new();
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The parsed `sculk-facts.txt`: `D` default states, `S` spreader parameters, `N` neighbour offsets, `C` collision-only blocks.
struct Facts {
    defaults: BTreeMap<String, String>,
    params: BTreeMap<String, String>,
    neighbours: Vec<[i32; 3]>,
    collision_only: BTreeSet<String>,
}

fn facts() -> Facts {
    let text = std::fs::read_to_string(wp6s_dir().join("sculk-facts.txt")).unwrap();
    let mut f = Facts {
        defaults: BTreeMap::new(),
        params: BTreeMap::new(),
        neighbours: Vec::new(),
        collision_only: BTreeSet::new(),
    };
    for line in text.lines() {
        let p: Vec<&str> = line.splitn(3, ' ').collect();
        match p[0] {
            "D" => {
                f.defaults.insert(p[1].to_owned(), p[2].to_owned());
            }
            "S" => {
                f.params.insert(p[1].to_owned(), p[2].to_owned());
            }
            "N" => {
                let q: Vec<i32> = line.split(' ').skip(1).map(|v| v.parse().unwrap()).collect();
                f.neighbours.push([q[0], q[1], q[2]]);
            }
            "C" => {
                f.collision_only.insert(p[1].to_owned());
            }
            other => panic!("unknown fact line {other}"),
        }
    }
    f
}

/// `Block{minecraft:x}[a=b,c=d]` as (block name, property pairs).
fn parse_state(text: &str) -> (String, Vec<(String, String)>) {
    let inner = text.strip_prefix("Block{").unwrap();
    let (name, rest) = inner.split_once('}').unwrap();
    let props = rest
        .strip_prefix('[')
        .and_then(|r| r.strip_suffix(']'))
        .map(|r| {
            r.split(',')
                .map(|kv| {
                    let (k, v) = kv.split_once('=').unwrap();
                    (k.to_owned(), v.to_owned())
                })
                .collect()
        })
        .unwrap_or_default();
    (name.to_owned(), props)
}

fn state_of_text(text: &str) -> u16 {
    let e = env();
    let (name, props) = parse_state(text);
    let props: Vec<(&str, &str)> = props.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let b = e.block_index(&name).unwrap() as usize;
    e.ir.blocks.state_id(b, &props).unwrap() as u16
}

#[test]
fn sculk_simple_block_keeps_vanilla_lenient_state_properties() {
    let e = env();
    for (name, expected) in [
        ("minecraft:sculk_catalyst", "minecraft:sculk_catalyst"),
        ("minecraft:sculk_sensor", "minecraft:sculk_sensor"),
        ("minecraft:sculk_shrieker", "minecraft:sculk_shrieker"),
    ] {
        for extra in [
            ("properties", map(&[("snowy", s("false"))])),
            ("properties", map(&[("facing", s("east"))])),
            ("properties", map(&[("waterlogged", s("not_a_boolean"))])),
            ("properties", Value::I32(1)),
            ("unknown_field", Value::Bool(true)),
        ] {
            let value = map(&[
                ("type", s("minecraft:simple_block")),
                ("to_place", map(&[("id", s(name)), extra])),
            ]);
            let got = super::sculk::simple_block_state_for_tests(e, &value).unwrap();
            assert_eq!(got, state_of_text(&facts().defaults[expected]), "{value:?}");
        }
    }
}

#[test]
fn sculk_sequence_accepts_the_vanilla_valid_property_fixtures() {
    let e = env();
    for bytes in [
        include_bytes!("../../../../../fixtures/26.3/features/wp6s/lenient-state-snowy.gval").as_slice(),
        include_bytes!("../../../../../fixtures/26.3/features/wp6s/lenient-state-facing.gval").as_slice(),
        include_bytes!("../../../../../fixtures/26.3/features/wp6s/lenient-state-waterlogged.gval").as_slice(),
    ] {
        let value = Value::decode_gval(bytes).unwrap();
        assert!(
            matches!(FeatureSlot::compile(e, &value), FeatureSlot::Implemented(_)),
            "{value:?}"
        );
    }
}

#[test]
fn sculk_facts_equal_the_jvm_golden() {
    let e = env();
    let f = facts();
    let ids = SculkIds::resolve(e).unwrap();
    // default states
    assert_eq!(state_of_text(&f.defaults["minecraft:sculk"]), ids.sculk_state);
    assert_eq!(state_of_text(&f.defaults["minecraft:sculk_vein"]), ids.vein_by_code[0]);
    assert_eq!(state_of_text(&f.defaults["minecraft:sculk_sensor"]), ids.sensor_dry);
    assert_eq!(state_of_text(&f.defaults["minecraft:water"]), ids.water_state);
    assert_eq!(state_of_text(&f.defaults["minecraft:air"]), ids.air_state);
    assert_eq!(state_of_text(&f.defaults["shrieker_summon"]), ids.shrieker_dry);
    // the property defaults the local simple_block uses
    let cfg = |name: &str, extra: &[(&str, Value)]| {
        let mut state = vec![("id", s(name))];
        state.extend(extra.iter().cloned());
        map(&[("type", s("minecraft:simple_block")), ("to_place", map(&state))])
    };
    let seq = |inner: Value| {
        map(&[
            ("type", s("minecraft:sequence")),
            (
                "features",
                Value::List(vec![
                    map(&[
                        ("feature", patch_value(1, 1, 1, 0, 1)),
                        ("placement", Value::List(vec![])),
                    ]),
                    map(&[("feature", inner), ("placement", Value::List(vec![]))]),
                ]),
            ),
        ])
    };
    for (name, key) in [
        ("minecraft:sculk_catalyst", "minecraft:sculk_catalyst"),
        ("minecraft:sculk_sensor", "minecraft:sculk_sensor"),
        ("minecraft:sculk_shrieker", "minecraft:sculk_shrieker"),
    ] {
        match FeatureSlot::compile(e, &seq(cfg(name, &[]))) {
            FeatureSlot::Implemented(_) => {}
            other => panic!("{name}: {other:?}"),
        }
        let _ = key;
    }
    let simple = super::sculk::simple_block_state_for_tests(e, &cfg("minecraft:sculk_catalyst", &[])).unwrap();
    assert_eq!(simple, state_of_text(&f.defaults["minecraft:sculk_catalyst"]));
    let simple = super::sculk::simple_block_state_for_tests(e, &cfg("minecraft:sculk_sensor", &[])).unwrap();
    assert_eq!(simple, ids.sensor_dry);
    let simple = super::sculk::simple_block_state_for_tests(e, &cfg("minecraft:sculk_shrieker", &[])).unwrap();
    assert_eq!(simple, state_of_text(&f.defaults["minecraft:sculk_shrieker"]));
    // spreader parameters
    assert_eq!(f.params["worldgen"], "1");
    assert_eq!(f.params["growthSpawnCost"], GROWTH_SPAWN_COST.to_string());
    assert_eq!(f.params["noGrowthRadius"], NO_GROWTH_RADIUS.to_string());
    assert_eq!(f.params["chargeDecayRate"], CHARGE_DECAY_RATE.to_string());
    assert_eq!(f.params["additionalDecayRate"], ADDITIONAL_DECAY_RATE.to_string());
    assert_eq!(f.params["replaceable"], "minecraft:sculk_replaceable_world_gen");
    let _ = MAX_CURSOR_DISTANCE;
    // the cursor neighbour offsets in stored order
    assert_eq!(f.neighbours, NON_CORNER_NEIGHBOURS.to_vec());
    // MultifaceBlock.canAttachTo reads the collision shape too: only leaves and the chorus flower differ from the support
    // shape, and their collision shape is a full cube (the tool fails otherwise), so `full collision block` stands in
    let want: BTreeSet<String> = [
        "acacia_leaves",
        "azalea_leaves",
        "birch_leaves",
        "cherry_leaves",
        "chorus_flower",
        "dark_oak_leaves",
        "flowering_azalea_leaves",
        "jungle_leaves",
        "mangrove_leaves",
        "oak_leaves",
        "orange_poplar_leaves",
        "pale_oak_leaves",
        "red_poplar_leaves",
        "spruce_leaves",
        "yellow_poplar_leaves",
    ]
    .iter()
    .map(|n| format!("minecraft:{n}"))
    .collect();
    assert_eq!(f.collision_only, want);
    for name in &f.collision_only {
        let b = e.block_index(name).unwrap();
        let mut states = 0;
        for st in e.states.iter().filter(|st| st.block == b) {
            states += 1;
            assert!(super::sculk_ids::full_collision_block(st), "{name}");
            assert!((0..6).all(|face| !st.face_sturdy_full(face)), "{name}");
        }
        assert!(states > 0);
    }
}

#[test]
fn sculk_patch_config_follows_the_codec_ranges() {
    let e = env();
    let ok = |v: Value| matches!(FeatureSlot::compile(e, &v), FeatureSlot::Implemented(_));
    assert!(ok(patch_value(1, 1, 1, 0, 0)));
    assert!(ok(patch_value(32, 500, 64, 8, 8)));
    for bad in [
        patch_value(0, 1, 1, 0, 0),
        patch_value(33, 1, 1, 0, 0),
        patch_value(1, 0, 1, 0, 0),
        patch_value(1, 501, 1, 0, 0),
        patch_value(1, 1, 0, 0, 0),
        patch_value(1, 1, 65, 0, 0),
        patch_value(1, 1, 1, -1, 0),
        patch_value(1, 1, 1, 9, 0),
        patch_value(1, 1, 1, 0, -1),
        patch_value(1, 1, 1, 0, 9),
    ] {
        assert!(
            matches!(FeatureSlot::compile(e, &bad), FeatureSlot::Broken(ExecError::Config(_))),
            "{bad:?}"
        );
    }
    // a missing or mistyped field is a configuration error, not a default
    let mut missing = patch_value(1, 1, 1, 0, 0);
    if let Value::Map(f) = &mut missing {
        f.retain(|(k, _)| k != "spread_rounds");
    }
    assert!(matches!(
        FeatureSlot::compile(e, &missing),
        FeatureSlot::Broken(ExecError::Config(_))
    ));
    let typed = map(&[
        ("type", s("minecraft:sculk_patch")),
        ("charge_count", Value::F32(1.0)),
        ("amount_per_charge", Value::I32(1)),
        ("spread_attempts", Value::I32(1)),
        ("growth_rounds", Value::I32(0)),
        ("spread_rounds", Value::I32(0)),
    ]);
    assert!(matches!(
        FeatureSlot::compile(e, &typed),
        FeatureSlot::Broken(ExecError::Config(_))
    ));
}

#[test]
fn registration_claims_only_the_sculk_features() {
    let e = env();
    let seq = |inner: Vec<Value>, ty: &str| {
        map(&[
            ("type", s(ty)),
            (
                "features",
                Value::List(
                    inner
                        .into_iter()
                        .map(|f| map(&[("feature", f), ("placement", Value::List(vec![]))]))
                        .collect(),
                ),
            ),
        ])
    };
    let catalyst = map(&[
        ("type", s("minecraft:simple_block")),
        (
            "to_place",
            map(&[
                ("id", s("minecraft:sculk_catalyst")),
                ("properties", map(&[("bloom", s("false"))])),
            ]),
        ),
    ]);
    // a sequence with a sculk patch compiles; the same shapes without one are left to the other packages
    let with_patch = seq(vec![patch_value(1, 1, 1, 0, 1), catalyst.clone()], "minecraft:sequence");
    assert!(matches!(
        FeatureSlot::compile(e, &with_patch),
        FeatureSlot::Implemented(Implemented::Wp6s(_))
    ));
    let overlay = seq(vec![patch_value(1, 1, 1, 0, 1), catalyst.clone()], "minecraft:overlay");
    assert!(matches!(
        FeatureSlot::compile(e, &overlay),
        FeatureSlot::Implemented(Implemented::Wp6s(_))
    ));
    let without = seq(vec![catalyst.clone(), catalyst.clone()], "minecraft:sequence");
    // since WP6 the general `sequence` is implemented by the vegetation package
    assert!(matches!(
        FeatureSlot::compile(e, &without),
        FeatureSlot::Implemented(Implemented::Veg(_))
    ));
    // a sibling the package does not model keeps the whole sequence unclaimed
    let other = map(&[("type", s("minecraft:no_op"))]);
    let mixed = seq(vec![patch_value(1, 1, 1, 0, 1), other], "minecraft:sequence");
    assert!(matches!(
        FeatureSlot::compile(e, &mixed),
        FeatureSlot::Implemented(Implemented::Veg(_))
    ));
    // a simple block of another block, or one that schedules a tick, is not the sculk catalyst
    let stone = map(&[
        ("type", s("minecraft:simple_block")),
        ("to_place", s("minecraft:stone")),
    ]);
    let mixed = seq(vec![patch_value(1, 1, 1, 0, 1), stone], "minecraft:sequence");
    // not claimed by the sculk package (the vegetation package may still take or reject it)
    assert!(!matches!(
        FeatureSlot::compile(e, &mixed),
        FeatureSlot::Implemented(Implemented::Wp6s(_))
    ));
    let ticking = map(&[
        ("type", s("minecraft:simple_block")),
        ("schedule_tick", Value::Bool(true)),
        (
            "to_place",
            map(&[
                ("id", s("minecraft:sculk_catalyst")),
                ("properties", map(&[("bloom", s("false"))])),
            ]),
        ),
    ]);
    let mixed = seq(vec![patch_value(1, 1, 1, 0, 1), ticking], "minecraft:sequence");
    assert!(!matches!(
        FeatureSlot::compile(e, &mixed),
        FeatureSlot::Implemented(Implemented::Wp6s(_))
    ));
    // a registry reference instead of an inline feature cannot be resolved here
    let reference = map(&[
        ("type", s("minecraft:sequence")),
        ("features", Value::List(vec![s("minecraft:sculk_patch_deep_dark")])),
    ]);
    // (the vegetation package's nested placed features do resolve registry names)
    assert!(!matches!(
        FeatureSlot::compile(e, &reference),
        FeatureSlot::Implemented(Implemented::Wp6s(_))
    ));
    // other types are none of the package's business
    for ty in [
        "minecraft:ore",
        "minecraft:simple_block",
        "minecraft:multiface_growth",
        "minecraft:random_selector",
    ] {
        let value = map(&[("type", s(ty))]);
        let c = super::cfg::cfg(&value, "x").unwrap();
        assert!(register_wp6s(e, ty.strip_prefix("minecraft:").unwrap(), &c)
            .unwrap()
            .is_none());
    }
    // The deep dark sequence belongs to WP6S; generic vein growth is handled by the vegetation adapter.
    let mut implemented = Vec::new();
    for (i, node) in e.ir.programs.nodes.iter().enumerate() {
        if let (Some(name), Some(FeatureSlot::Implemented(Implemented::Wp6s(f)))) = (node.name.as_deref(), e.feature(i))
        {
            implemented.push((name.to_owned(), f.type_name()));
        }
    }
    assert_eq!(
        implemented,
        vec![("minecraft:sculk_patch_deep_dark".to_owned(), "sequence")]
    );
}

/// A flat deepslate world around chunk (0, 0), a small cave and a sculk patch config: cases that need no JVM.
fn cave_world(surface: i32) -> SnapshotWorld {
    super::testing::flat_world(env(), "minecraft:deepslate", surface)
}

fn run_patch(world: &SnapshotWorld, cfg: &SculkPatchCfg, seed: i64, pos: BlockPos) -> (bool, u64) {
    let e = env();
    let ctx = FeatureCtx::new(e, world, None);
    let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
    let mut random = TracedRandom::new(&mut base, false);
    let r = cfg.place(&ctx, &mut random, pos).unwrap();
    (r, random.draws.draws)
}

#[test]
fn simple_block_ignores_unknown_vanilla_properties_in_sculk_sequence() {
    let e = env();
    let w = cave_world(40);
    for (name, bytes) in [
        (
            "snowy",
            &include_bytes!("../../../../../fixtures/26.3/features/wp6/minimal-0.gval")[..],
        ),
        (
            "facing",
            &include_bytes!("../../../../../fixtures/26.3/features/wp6/minimal-1.gval")[..],
        ),
        (
            "waterlogged",
            &include_bytes!("../../../../../fixtures/26.3/features/wp6/minimal-2.gval")[..],
        ),
    ] {
        let value = Value::decode_gval(bytes).unwrap();
        let FeatureSlot::Implemented(f) = FeatureSlot::compile(e, &value) else {
            panic!("{name}: vanilla-valid sequence must compile")
        };
        let ctx = FeatureCtx::new(e, &w, None);
        let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 123456789);
        let mut random = TracedRandom::new(&mut base, false);
        assert!(!f.place(&ctx, &mut random, BlockPos::new(0, 80, 0)).unwrap(), "{name}");
        assert_eq!(random.draws.draws, 0, "{name}");
    }
}

#[test]
fn a_patch_needs_a_start_in_sculk_or_air_or_still_water_next_to_a_full_block() {
    let e = env();
    let cfg = SculkPatchCfg::new(e, 2, 20, 8, 0, 1).unwrap();
    let w = cave_world(40);
    // inside solid rock: not air, not sculk
    assert_eq!(run_patch(&w, &cfg, 1, BlockPos::new(4, 10, 4)), (false, 0));
    // air above the surface with nothing full around it except the ground below: starts
    let (placed, draws) = run_patch(&w, &cfg, 1, BlockPos::new(4, 41, 4));
    assert!(placed && draws > 0);
    // air two blocks above the ground: no full neighbour
    let w = cave_world(40);
    assert_eq!(run_patch(&w, &cfg, 1, BlockPos::new(4, 43, 4)), (false, 0));
    // still water next to the ground counts like air, flowing water does not
    let mut w = cave_world(40);
    let water = e.default_state(e.block_index("minecraft:water").unwrap()).unwrap();
    w.set_state(BlockPos::new(4, 41, 4), water).unwrap();
    assert!(run_patch(&w, &cfg, 1, BlockPos::new(4, 41, 4)).0);
    let mut w = cave_world(40);
    let flowing = super::testing_wp4::state_with(e, "minecraft:water", &[("level", "3")]);
    w.set_state(BlockPos::new(4, 41, 4), flowing).unwrap();
    assert_eq!(run_patch(&w, &cfg, 1, BlockPos::new(4, 41, 4)), (false, 0));
}

#[test]
fn replay_support_is_the_same_hash_as_the_vanilla_diff_text() {
    // the SHA-256 helper is the one of the kernel's FDF1 canonical text: a known vector
    assert_eq!(
        sha256_hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// What a replay of a `FeaturesSynthSculk263` file saw.
#[derive(Debug, Default)]
pub(crate) struct ReplayStats {
    pub lines: usize,
    pub placed: usize,
    pub not_placed: usize,
    pub declined_where_vanilla_throws: usize,
    pub chains: usize,
    pub draws: u64,
}

/// Replays the synthetic sculk cases: per (frame, scenario) a fresh world from the frame, then the placements in order on
/// the same world; every line compares the result, the number of random draws and the SHA-256 of the canonical diff text
/// of everything written so far. A vanilla exception must be a decline here, and ends the chain.
pub(crate) fn replay_sculk_file(text: &str, frame: &dyn Fn(&str) -> Vec<u8>) -> ReplayStats {
    let e = env();
    let mut stats = ReplayStats::default();
    let mut frames: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut world: Option<(String, String, SnapshotWorld)> = None;
    for line in text.lines() {
        let p: Vec<&str> = line.split(' ').collect();
        assert!(p.len() == 15 || p.len() == 19, "{line}");
        let (name, scenario) = (p[0].to_owned(), p[1].to_owned());
        let int = |i: usize| -> i32 { p[i].parse().unwrap() };
        let key_matches = world.as_ref().is_some_and(|(n, s, _)| *n == name && *s == scenario);
        if !key_matches {
            let bytes = frames.entry(name.clone()).or_insert_with(|| frame(&name));
            world = Some((name.clone(), scenario.clone(), SnapshotWorld::decode(bytes, e).unwrap()));
            stats.chains += 1;
        }
        let w = &mut world.as_mut().unwrap().2;
        if p.len() == 19 {
            let overlay = p[15];
            let overlay_pos = BlockPos::new(p[16].parse().unwrap(), p[17].parse().unwrap(), p[18].parse().unwrap());
            let state = super::testing::state_of(e, overlay);
            assert!(w.region_set_block(overlay_pos, state, 2).unwrap());
        }
        let cfg = SculkPatchCfg::new(e, int(3), int(4), int(5), int(6), int(7)).unwrap();
        let seed: i64 = p[8].parse().unwrap();
        let pos = BlockPos::new(int(9), int(10), int(11));
        let ctx = FeatureCtx::new(e, w, None);
        let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        let mut random = TracedRandom::new(&mut base, false);
        let result = cfg.place(&ctx, &mut random, pos);
        let draws = random.draws.draws;
        stats.lines += 1;
        if p[12] == "throws" {
            assert!(result.is_err(), "vanilla throws, Rust must decline: {line}");
            stats.declined_where_vanilla_throws += 1;
            world = None;
            continue;
        }
        let result = result.unwrap_or_else(|e| panic!("{line}: unexpected decline {e}"));
        let diff = w.encode_diff(draws as i64).unwrap().0;
        let sha = sha256_hex(&super::diff::canonical_text(&diff).unwrap());
        assert_eq!(
            (result.to_string(), draws.to_string(), sha),
            (p[12].to_owned(), p[13].to_owned(), p[14].to_owned()),
            "{line}"
        );
        stats.placed += usize::from(result);
        stats.not_placed += usize::from(!result);
        stats.draws += draws;
    }
    stats
}

fn fixture_frame(name: &str) -> Vec<u8> {
    std::fs::read(wp6s_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn synthetic_sculk_tag_swap_cases_match_the_jvm() {
    let text = std::fs::read_to_string(wp6s_dir().join("synth-sculk-tag-swap.txt")).unwrap();
    let stats = replay_sculk_file(&text, &fixture_frame);
    assert!(stats.lines >= 30, "{stats:?}");
    assert_eq!(stats.declined_where_vanilla_throws, 0, "{stats:?}");
}

#[test]
fn synthetic_sculk_cases_match_the_jvm() {
    let text = std::fs::read_to_string(wp6s_dir().join("synth-sculk.txt")).unwrap();
    let stats = replay_sculk_file(&text, &fixture_frame);
    eprintln!("synthetic sculk replay: {stats:?}");
    assert!(stats.lines >= 400, "{stats:?}");
    assert!(stats.placed * 3 > stats.lines, "most cases place sculk: {stats:?}");
    assert!(stats.not_placed > 10, "{stats:?}");
}

/// The whole synthetic set of the audit (not committed; point `GAIUS_SCULK_SYNTH` at the file and `GAIUS_SCULK_FRAMES` at its frames).
#[test]
fn big_synthetic_sculk_set_matches_the_jvm_when_provided() {
    let (Some(file), Some(dir)) = (
        std::env::var_os("GAIUS_SCULK_SYNTH"),
        std::env::var_os("GAIUS_SCULK_FRAMES"),
    ) else {
        return;
    };
    let text = std::fs::read_to_string(file).unwrap();
    let dir = PathBuf::from(dir);
    let stats = replay_sculk_file(&text, &|name| std::fs::read(dir.join(name)).unwrap());
    eprintln!("big synthetic sculk replay: {stats:?}");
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

/// Mutates the `target`-th node (pre-order) of the tree.
fn mutate_nth(v: &mut Value, target: &mut usize, rng: &mut Xs) -> bool {
    if *target == 0 {
        match v {
            Value::I32(n) => {
                const X: [i32; 17] = [
                    i32::MIN,
                    -1,
                    0,
                    1,
                    2,
                    8,
                    9,
                    31,
                    32,
                    33,
                    64,
                    65,
                    500,
                    501,
                    1000,
                    i32::MAX - 1,
                    i32::MAX,
                ];
                *n = X[rng.below(X.len())];
            }
            Value::F32(f) => {
                const X: [f32; 6] = [f32::NAN, f32::INFINITY, -1.0, 0.0, 0.5, 1.5];
                *f = X[rng.below(X.len())];
            }
            Value::Bool(b) => *b = !*b,
            Value::Str(s) => {
                const X: [&str; 9] = [
                    "",
                    "minecraft:",
                    "minecraft:air",
                    "minecraft:sculk",
                    "minecraft:sculk_sensor",
                    "minecraft:sculk_catalyst",
                    "minecraft:sculk_patch",
                    "minecraft:sequence",
                    "minecraft:overlay",
                ];
                *s = X[rng.below(X.len())].to_owned();
            }
            Value::List(items) => match rng.below(4) {
                0 => items.clear(),
                1 => {
                    if let Some(first) = items.first().cloned() {
                        items.push(first);
                    }
                }
                2 => {
                    if !items.is_empty() {
                        items.remove(0);
                    }
                }
                _ => items.reverse(),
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
                _ => fields.push(("charge_count".to_owned(), Value::I32(rng.next() as i32))),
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

fn run_fuzz_feature(
    e: &'static super::env::ExecEnv,
    frame: &[u8],
    value: &Value,
    seed: i64,
    origin: BlockPos,
    tally: &mut [usize; 4],
) {
    match FeatureSlot::compile(e, value) {
        FeatureSlot::Implemented(f) => {
            tally[1] += 1;
            let world = SnapshotWorld::decode(frame, e).unwrap();
            let ctx = FeatureCtx::new(e, &world, None);
            let mut random = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
            match f.place(&ctx, &mut random, origin) {
                Ok(_) => tally[2] += 1,
                Err(_) => tally[3] += 1,
            }
            // whatever ran, the diff of the world is still a valid frame
            super::diff::validate_diff(&world.encode_diff(0).unwrap().0).unwrap();
        }
        FeatureSlot::NotImplemented(_) | FeatureSlot::Broken(_) => tally[0] += 1,
    }
}

/// Fuzz of the configuration path: structural mutations of the deep dark sequence and of plain patches (almost all rejected
/// at compile), plus in-range random patches at positions in and around the window that actually run.
/// `GAIUS_FEATURES_FUZZ` sets the number of iterations (default 3000; the audit run used 100000).
#[test]
fn mutated_sculk_configs_decline_or_run_but_never_panic() {
    let e = env();
    let frame = fixture_frame("frame-12345--41-2.fsn1");
    let deep_dark =
        e.ir.programs
            .nodes
            .iter()
            .find(|n| n.name.as_deref() == Some("minecraft:sculk_patch_deep_dark"))
            .map(|n| n.value.clone())
            .unwrap();
    let seeds = [deep_dark, patch_value(10, 32, 64, 0, 1), patch_value(3, 7, 5, 2, 2)];
    let origins = [
        BlockPos::new(-640, -20, 32),
        BlockPos::new(-656, -64, 16),
        BlockPos::new(-625, 40, 47),
        BlockPos::new(-641, -63, 15),
        BlockPos::new(-700, 0, 0),
        BlockPos::new(i32::MAX, i32::MAX, i32::MAX),
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        BlockPos::new(-640, i32::MIN, 32),
        BlockPos::new(-640, i32::MAX, 32),
        BlockPos::new(-640, 319, 32),
    ];
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let mut rng = Xs(0x2545_f491_4f6c_dd1d);
    // tally: rejected at compile, compiled, ran, declined while running
    let mut tally = [0usize; 4];
    for i in 0..iterations {
        let value = if i % 3 == 2 {
            // in range: random values, a start anywhere in the 3x3 window of the frame (centre chunk -41, 2)
            let v = |lo: i32, hi: i32, rng: &mut Xs| lo + rng.below((hi - lo + 1) as usize) as i32;
            patch_value(
                v(1, 6, &mut rng),
                v(1, 60, &mut rng),
                v(1, 10, &mut rng),
                v(0, 2, &mut rng),
                v(0, 2, &mut rng),
            )
        } else {
            let mut value = seeds[rng.below(seeds.len())].clone();
            for _ in 0..1 + rng.below(3) {
                let mut target = rng.below(count_nodes(&value));
                mutate_nth(&mut value, &mut target, &mut rng);
            }
            value
        };
        let origin = if i % 3 == 2 {
            BlockPos::new(
                -672 + rng.below(48) as i32,
                -64 + rng.below(110) as i32,
                16 + rng.below(48) as i32,
            )
        } else {
            origins[rng.below(origins.len())]
        };
        run_fuzz_feature(e, &frame, &value, i as i64, origin, &mut tally);
    }
    eprintln!(
        "mutated sculk configs: {} rejected at compile, {} compiled ({} ran, {} declined while running), 0 panics",
        tally[0], tally[1], tally[2], tally[3]
    );
    assert!(tally[0] > iterations / 10 && tally[2] > iterations / 10, "{tally:?}");
}

/// Fuzz of the frame path: truncated and bit-flipped deep dark frames through the whole kernel job.
/// `GAIUS_FEATURES_FUZZ_FRAMES` sets the number of damaged frames (default 600; the audit run used 50000).
#[test]
fn damaged_deep_dark_frames_decline_or_give_a_valid_diff_but_never_panic() {
    use super::kernel::{Kernel, Mode};
    let e = env();
    let frames: Vec<Vec<u8>> = ["frame-12345--41-2.fsn1", "frame-99-20--59.fsn1"]
        .iter()
        .map(|n| fixture_frame(n))
        .collect();
    let iterations: usize = std::env::var("GAIUS_FEATURES_FUZZ_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600);
    let mut kernel = Kernel::new(e);
    let mut rng = Xs(0x9e37_79b9_7f4a_7c15);
    let (mut declined, mut ran) = (0usize, 0usize);
    for _ in 0..iterations {
        let mut f = frames[rng.below(frames.len())].clone();
        match rng.below(3) {
            0 => f.truncate(rng.below(f.len())),
            1 => {
                for _ in 0..1 + rng.below(4) {
                    let at = rng.below(f.len());
                    f[at] ^= 1 << rng.below(8);
                }
            }
            _ => {
                // damage the header and the block table region more often than the bulk of the sections
                let at = rng.below(f.len().min(4096));
                f[at] = rng.next() as u8;
            }
        }
        match kernel.run(&f, Mode::Partial, false) {
            Ok(out) => {
                super::diff::validate_diff(&out.diff).unwrap();
                ran += 1;
            }
            Err(_) => declined += 1,
        }
    }
    eprintln!("damaged frames: {declined} declined, {ran} ran to a valid diff, 0 panics");
    assert!(declined > 0);
}

/// Per-job timing of the sculk program alone (no other feature runs): `GAIUS_SCULK_FRAMES=<dir of *.fsn1> cargo test --release
/// -p gaius-worldgen --lib bench_sculk_program -- --ignored --nocapture`. One round decodes the frame fresh, seeds the feature
/// exactly as the kernel does and runs the placed program of `sculk_patch_deep_dark` through the placer.
#[test]
#[ignore = "timing only"]
fn bench_sculk_program() {
    use super::placement::PlacementContext;
    use super::placer::FeaturePlacer;
    use super::world::WorldView as _;
    use std::time::Instant;
    let Some(dir) = std::env::var_os("GAIUS_SCULK_FRAMES") else {
        eprintln!("GAIUS_SCULK_FRAMES not set");
        return;
    };
    let rounds: usize = std::env::var("GAIUS_SCULK_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let e = env();
    let program =
        e.ir.programs
            .nodes
            .iter()
            .position(|n| n.name.as_deref() == Some("minecraft:sculk_patch_deep_dark"))
            .unwrap();
    // the (step, index) of the program in the sorted feature sequence
    let (step, index) =
        e.ir.sequence
            .steps
            .iter()
            .enumerate()
            .find_map(|(s, list)| list.iter().position(|p| *p == Some(program as u32)).map(|i| (s, i)))
            .unwrap();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(PathBuf::from(dir))
        .unwrap()
        .filter_map(|x| x.ok().map(|x| x.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    paths.sort();
    let compiled = e.program(program).unwrap();
    let Some(FeatureSlot::Implemented(feature)) = e.feature(program) else {
        panic!("sculk is not implemented")
    };
    let (mut all, mut wrote) = (Vec::new(), Vec::new());
    let mut world: Option<SnapshotWorld> = None;
    for round in 0..rounds {
        for p in &paths {
            let bytes = std::fs::read(p).unwrap();
            match world.as_mut() {
                Some(w) => w.decode_into(&bytes, e).unwrap(),
                None => world = Some(SnapshotWorld::decode(&bytes, e).unwrap()),
            }
            let w = world.as_ref().unwrap();
            let (cx, cz) = w.chunk();
            let origin = BlockPos::new(cx * 16, w.min_y(), cz * 16);
            let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 0);
            let seed = base.set_decoration_seed(w.seed(), origin.x, origin.z);
            base.set_feature_seed(seed, index as i32, step as i32);
            let mut random = TracedRandom::new(&mut base, false);
            let pctx = PlacementContext::new(e, w, Some(program));
            let fctx = FeatureCtx::new(e, w, None);
            w.begin_write_trace(false);
            let t = Instant::now();
            FeaturePlacer::place(&pctx, &mut random, compiled, origin, &mut |r, pos| {
                feature.place(&fctx, r, pos)
            })
            .unwrap();
            let ns = t.elapsed().as_nanos() as u64;
            let writes = w.take_write_trace().unwrap().count;
            if round > 0 {
                all.push(ns);
                if writes > 0 {
                    wrote.push(ns);
                }
            }
        }
    }
    let pct = |v: &mut Vec<u64>, q: f64| -> f64 {
        v.sort_unstable();
        if v.is_empty() {
            return 0.0;
        }
        v[((v.len() - 1) as f64 * q).round() as usize] as f64 / 1e6
    };
    eprintln!(
        "SCULK_BENCH jobs={} p50={:.3} p95={:.3} max={:.3} ms | jobs that wrote={} p50={:.3} p95={:.3} ms",
        all.len(),
        pct(&mut all.clone(), 0.5),
        pct(&mut all.clone(), 0.95),
        pct(&mut all.clone(), 1.0),
        wrote.len(),
        pct(&mut wrote.clone(), 0.5),
        pct(&mut wrote.clone(), 0.95)
    );
}

#[test]
fn a_sculk_simple_block_is_written_with_flags_two_and_a_block_entity_marker() {
    let e = env();
    let ids = SculkIds::resolve(e).unwrap();
    let value = map(&[
        ("type", s("minecraft:sequence")),
        (
            "features",
            Value::List(vec![
                map(&[
                    ("feature", patch_value(1, 1, 1, 0, 1)),
                    ("placement", Value::List(vec![])),
                ]),
                map(&[
                    (
                        "feature",
                        map(&[
                            ("type", s("minecraft:simple_block")),
                            (
                                "to_place",
                                map(&[
                                    ("id", s("minecraft:sculk_catalyst")),
                                    ("properties", map(&[("bloom", s("false"))])),
                                ]),
                            ),
                        ]),
                    ),
                    ("placement", Value::List(vec![])),
                ]),
            ]),
        ),
    ]);
    let FeatureSlot::Implemented(f) = FeatureSlot::compile(e, &value) else {
        panic!("sequence not implemented")
    };
    // a patch that cannot start (inside rock) stops the sequence: no catalyst
    let w = cave_world(40);
    w.begin_write_trace(true);
    let ctx = FeatureCtx::new(e, &w, None);
    let mut random = super::testing_wp4::ScriptedRandom::new(&[]);
    assert!(!f.place(&ctx, &mut random, BlockPos::new(4, 10, 4)).unwrap());
    assert_eq!(w.take_write_trace().unwrap().count, 0);
    // a start in the air above the ground: the patch grows (draws need a real source), then the catalyst is set with flags 2
    let w = cave_world(40);
    w.begin_write_trace(true);
    let ctx = FeatureCtx::new(e, &w, None);
    let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 5);
    let mut random = TracedRandom::new(&mut base, false);
    assert!(f.place(&ctx, &mut random, BlockPos::new(4, 41, 4)).unwrap());
    let trace = w.take_write_trace().unwrap();
    let last = trace.events.as_ref().unwrap().last().unwrap();
    assert_eq!(
        (last.pos, last.flags),
        (BlockPos::new(4, 41, 4), 2 | 0x1000),
        "{last:?}"
    );
    assert_eq!(
        w.state_id(BlockPos::new(4, 41, 4)).unwrap(),
        e.ir.blocks
            .state_id(ids.catalyst as usize, &[("bloom", "false")])
            .map(|g| g as u16)
            .unwrap()
    );
}

/// The ancient city sequence of the data pack (`worldgen/feature/sculk_patch_ancient_city.json`): a patch, then an overlay of a
/// catalyst on half of the starts and one to three shrieker tries around the start. The overworld image does not contain it
/// (only structures use it), so the value is written out here exactly as the data pack has it.
pub(crate) fn ancient_city_value() -> Value {
    let uniform = |lo: i32, hi: i32| {
        map(&[
            ("type", s("minecraft:uniform")),
            ("min_inclusive", Value::I32(lo)),
            ("max_inclusive", Value::I32(hi)),
        ])
    };
    let sturdy_up = map(&[
        ("type", s("minecraft:has_sturdy_face")),
        ("direction", s("up")),
        (
            "offset",
            Value::List(vec![Value::I32(0), Value::I32(-1), Value::I32(0)]),
        ),
    ]);
    let block = |id: &str, props: &[(&str, &str)]| {
        map(&[
            ("type", s("minecraft:simple_block")),
            (
                "to_place",
                map(&[
                    ("id", s(id)),
                    (
                        "properties",
                        map(&props.iter().map(|(k, v)| (*k, s(v))).collect::<Vec<_>>()),
                    ),
                ]),
            ),
        ])
    };
    let catalyst = map(&[
        ("feature", block("minecraft:sculk_catalyst", &[("bloom", "false")])),
        (
            "placement",
            Value::List(vec![
                map(&[("type", s("minecraft:random_chance")), ("chance", Value::F32(0.5))]),
                map(&[
                    ("type", s("minecraft:block_predicate_filter")),
                    ("predicate", sturdy_up.clone()),
                ]),
            ]),
        ),
    ]);
    let shrieker = map(&[
        (
            "feature",
            block(
                "minecraft:sculk_shrieker",
                &[("can_summon", "true"), ("shrieking", "false"), ("waterlogged", "false")],
            ),
        ),
        (
            "placement",
            Value::List(vec![
                map(&[("type", s("minecraft:count")), ("count", uniform(1, 3))]),
                map(&[
                    ("type", s("minecraft:offset")),
                    ("x", uniform(-2, 2)),
                    ("y", uniform(-2, 2)),
                    ("z", uniform(-2, 2)),
                ]),
                map(&[
                    ("type", s("minecraft:block_predicate_filter")),
                    (
                        "predicate",
                        map(&[
                            ("type", s("minecraft:all_of")),
                            (
                                "predicates",
                                Value::List(vec![
                                    map(&[("type", s("minecraft:matching_block_tag")), ("tag", s("minecraft:air"))]),
                                    sturdy_up,
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ]),
        ),
    ]);
    map(&[
        ("type", s("minecraft:sequence")),
        (
            "features",
            Value::List(vec![
                map(&[
                    ("feature", patch_value(10, 32, 64, 0, 1)),
                    ("placement", Value::List(vec![])),
                ]),
                map(&[
                    (
                        "feature",
                        map(&[
                            ("type", s("minecraft:overlay")),
                            ("features", Value::List(vec![catalyst, shrieker])),
                        ]),
                    ),
                    ("placement", Value::List(vec![])),
                ]),
            ]),
        ),
    ])
}

/// Replays `<out>.features` of the synthetic run: the registry features `sculk_patch_deep_dark` and
/// `sculk_patch_ancient_city`, called as `Feature.place` on a chain of placements. Returns (lines, placed, throws).
pub(crate) fn replay_feature_file(text: &str, frame: &dyn Fn(&str) -> Vec<u8>) -> (usize, usize, usize) {
    let e = env();
    let deep_dark =
        e.ir.programs
            .nodes
            .iter()
            .find(|n| {
                n.kind == crate::features::program::ProgramKind::Configured
                    && n.name.as_deref() == Some("minecraft:sculk_patch_deep_dark")
            })
            .map(|n| n.value.clone())
            .unwrap();
    let compile = |v: &Value| match FeatureSlot::compile(e, v) {
        FeatureSlot::Implemented(f) => f,
        other => panic!("{other:?}"),
    };
    let (dd, ancient) = (compile(&deep_dark), compile(&ancient_city_value()));
    let (mut lines, mut placed, mut throws) = (0, 0, 0);
    let mut world: Option<(String, String, SnapshotWorld)> = None;
    for line in text.lines() {
        let p: Vec<&str> = line.split(' ').collect();
        assert_eq!(p.len(), 11, "{line}");
        let key_matches = world.as_ref().is_some_and(|(n, sc, _)| *n == p[0] && *sc == p[1]);
        if !key_matches {
            world = Some((
                p[0].to_owned(),
                p[1].to_owned(),
                SnapshotWorld::decode(&frame(p[0]), e).unwrap(),
            ));
        }
        let w = &world.as_ref().unwrap().2;
        let f = match p[3] {
            "sculk_patch_deep_dark" => &dd,
            "sculk_patch_ancient_city" => &ancient,
            other => panic!("{other}"),
        };
        let ctx = FeatureCtx::new(e, w, None);
        let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, p[4].parse().unwrap());
        let mut random = TracedRandom::new(&mut base, false);
        let pos = BlockPos::new(p[5].parse().unwrap(), p[6].parse().unwrap(), p[7].parse().unwrap());
        let result = f.place(&ctx, &mut random, pos);
        lines += 1;
        if p[8] == "throws" {
            assert!(result.is_err(), "vanilla throws, Rust must decline: {line}");
            throws += 1;
            world = None;
            continue;
        }
        let result = result.unwrap_or_else(|e| panic!("{line}: unexpected decline {e}"));
        let draws = random.draws.draws;
        let diff = w.encode_diff(draws as i64).unwrap().0;
        let sha = sha256_hex(&super::diff::canonical_text(&diff).unwrap());
        assert_eq!(
            (result.to_string(), draws.to_string(), sha),
            (p[8].to_owned(), p[9].to_owned(), p[10].to_owned()),
            "{line}"
        );
        placed += usize::from(result);
    }
    (lines, placed, throws)
}

#[test]
fn the_registry_sculk_features_match_the_jvm() {
    let text = std::fs::read_to_string(wp6s_dir().join("synth-sculk.features.txt")).unwrap();
    let (lines, placed, throws) = replay_feature_file(&text, &fixture_frame);
    eprintln!("registry sculk features: {lines} lines, {placed} placed, {throws} vanilla throws");
    assert!(lines >= 400 && placed > 60, "{lines} {placed}");
}

#[test]
fn big_registry_feature_set_matches_the_jvm_when_provided() {
    let (Some(file), Some(dir)) = (
        std::env::var_os("GAIUS_SCULK_SYNTH"),
        std::env::var_os("GAIUS_SCULK_FRAMES"),
    ) else {
        return;
    };
    let mut name = file.clone();
    name.push(".features");
    let Ok(text) = std::fs::read_to_string(name) else {
        return;
    };
    let dir = PathBuf::from(dir);
    let (lines, placed, throws) = replay_feature_file(&text, &|name| std::fs::read(dir.join(name)).unwrap());
    eprintln!("big registry sculk features: {lines} lines, {placed} placed, {throws} vanilla throws");
}
