//! Named unit tests of the shared WP6 bodies (selectors, nested placed features, simple_block, block_column, the block
//! state providers and the `canSurvive` rules). Every `mutant(..)` hook of those files has a killer here (see
//! `golden/features/wp6/mutation-loop-core.sh`): the tests run hand-made worlds with a scripted random source, so draw
//! counts, draw order and written blocks are all asserted.

use super::bsp::{dual_count_for_tests, index_by_noise_for_tests, Bsp};
use super::survive::can_survive;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
use crate::features::exec::testing::{env, flat_world, state_of};
use crate::features::exec::testing_wp4::{parse_diff, state_with, ScriptedRandom};
use crate::features::exec::world::{SnapshotWorld, WorldView};
use crate::features::exec::ExecError;
use crate::features::pos::BlockPos;
use crate::features::value::Value;

fn s(v: &str) -> Value {
    Value::Str(v.to_owned())
}

fn l(items: Vec<Value>) -> Value {
    Value::List(items)
}

fn map(fields: &[(&str, Value)]) -> Value {
    let mut f: Vec<(String, Value)> = fields.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    f.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Map(f)
}

fn state_value(id: &str) -> Value {
    map(&[("id", s(id))])
}

/// `{type: simple_block, to_place: {id}}`.
fn simple(id: &str) -> Value {
    map(&[("type", s("minecraft:simple_block")), ("to_place", state_value(id))])
}

/// A placed feature without modifiers.
fn placed(feature: Value) -> Value {
    map(&[("feature", feature), ("placement", l(vec![]))])
}

fn compile(v: &Value) -> Implemented {
    match FeatureSlot::compile(env(), v) {
        FeatureSlot::Implemented(f) => f,
        other => panic!("{other:?}"),
    }
}

#[test]
fn production_nested_missing_feature_is_reported_instead_of_becoming_a_noop() {
    let value = map(&[
        ("type", s("minecraft:sequence")),
        (
            "features",
            l(vec![map(&[
                ("feature", map(&[("type", s("minecraft:end_spike"))])),
                ("placement", l(vec![])),
            ])]),
        ),
    ]);
    assert!(matches!(
        FeatureSlot::compile(env(), &value),
        FeatureSlot::NotImplemented(name) if name == "end_spike"
    ));
}

/// Raw `next(24)` value whose `nextFloat()` is `numerator / 2^24`.
fn float_raw(f: f32) -> i32 {
    (f * 16_777_216.0) as i32
}

const POS: BlockPos = BlockPos::new(4, 64, 4);

fn world(ground: &str) -> SnapshotWorld {
    flat_world(env(), ground, 63)
}

fn at(w: &SnapshotWorld, pos: BlockPos) -> StateId {
    w.state_id(pos).expect("state")
}

fn run(f: &Implemented, w: &SnapshotWorld, raws: &[i32]) -> (bool, u64) {
    let ctx = FeatureCtx::new(env(), w, None);
    let mut rng = ScriptedRandom::new(raws);
    let r = f.place(&ctx, &mut rng, POS).expect("place");
    (r, rng.draws)
}

fn st(name: &str, props: &[(&str, &str)]) -> StateId {
    state_with(env(), name, props)
}

// ----------------------------------------------------------------------------------------------------------------
// selectors
// ----------------------------------------------------------------------------------------------------------------

fn random_selector() -> Implemented {
    compile(&map(&[
        ("type", s("minecraft:random_selector")),
        (
            "features",
            l(vec![
                map(&[
                    ("chance", Value::F32(0.25)),
                    ("feature", placed(simple("minecraft:clay"))),
                ]),
                map(&[
                    ("chance", Value::F32(0.5)),
                    ("feature", placed(simple("minecraft:sand"))),
                ]),
            ]),
        ),
        ("default", placed(simple("minecraft:gravel"))),
    ]))
}

#[test]
fn random_selector_tries_the_chances_in_order_and_falls_back_to_the_default() {
    let e = env();
    let f = random_selector();
    for (raws, want, draws) in [
        (vec![float_raw(0.1)], "minecraft:clay", 1),
        (vec![float_raw(0.3), float_raw(0.3)], "minecraft:sand", 2),
        (vec![float_raw(0.75), float_raw(0.75)], "minecraft:gravel", 2),
    ] {
        let w = world("minecraft:dirt");
        let (placed, d) = run(&f, &w, &raws);
        assert!(placed);
        assert_eq!(at(&w, POS), state_of(e, want), "{raws:?}");
        assert_eq!(
            d, draws,
            "{raws:?}: one nextFloat per tried entry, none for the default"
        );
    }
}

#[test]
fn selector_chance_le_hook_is_killed_by_a_draw_equal_to_the_chance() {
    // nextFloat() == 0.25 exactly: `nextFloat < chance` is false, the second entry (0.5) misses at 0.75 too
    let w = world("minecraft:dirt");
    let (_, d) = run(&random_selector(), &w, &[float_raw(0.25), float_raw(0.75)]);
    assert_eq!(at(&w, POS), state_of(env(), "minecraft:gravel"));
    assert_eq!(d, 2);
}

#[test]
fn random_selector_draws_nothing_after_the_hit() {
    let w = world("minecraft:dirt");
    let (_, d) = run(&random_selector(), &w, &[float_raw(0.1), 7, 7, 7]);
    assert_eq!(
        d, 1,
        "selector-random-draws-all-chances: the entries after the hit are not drawn for"
    );
}

#[test]
fn weighted_selector_draws_once_and_walks_the_cumulative_weights() {
    let e = env();
    let f = compile(&map(&[
        ("type", s("minecraft:weighted_random_selector")),
        (
            "features",
            l(vec![
                map(&[("data", placed(simple("minecraft:clay"))), ("weight", Value::I32(2))]),
                map(&[("data", placed(simple("minecraft:sand"))), ("weight", Value::I32(3))]),
            ]),
        ),
    ]));
    for (raw, want) in [
        (0, "minecraft:clay"),
        (1, "minecraft:clay"),
        (2, "minecraft:sand"),
        (4, "minecraft:sand"),
    ] {
        let w = world("minecraft:dirt");
        let (_, d) = run(&f, &w, &[raw]);
        assert_eq!(
            at(&w, POS),
            state_of(e, want),
            "nextInt(5) = {raw}: index 2 is the first of the second entry"
        );
        assert_eq!(d, 1);
    }
}

#[test]
fn simple_selector_uses_nextint_of_the_list_size() {
    let f = compile(&map(&[
        ("type", s("minecraft:simple_random_selector")),
        (
            "features",
            l(vec![
                placed(simple("minecraft:clay")),
                placed(simple("minecraft:sand")),
                placed(simple("minecraft:gravel")),
            ]),
        ),
    ]));
    let w = world("minecraft:dirt");
    let (_, d) = run(&f, &w, &[2]);
    assert_eq!(at(&w, POS), state_of(env(), "minecraft:gravel"), "nextInt(3) = 2");
    assert_eq!(d, 1);
}

#[test]
fn boolean_selector_true_takes_feature_true() {
    let f = compile(&map(&[
        ("type", s("minecraft:random_boolean_selector")),
        ("feature_true", placed(simple("minecraft:clay"))),
        ("feature_false", placed(simple("minecraft:sand"))),
    ]));
    let w = world("minecraft:dirt");
    run(&f, &w, &[1]);
    assert_eq!(at(&w, POS), state_of(env(), "minecraft:clay"));
    let w = world("minecraft:dirt");
    run(&f, &w, &[0]);
    assert_eq!(at(&w, POS), state_of(env(), "minecraft:sand"));
}

#[test]
fn sequence_stops_at_the_first_failing_feature() {
    let e = env();
    // tall grass cannot survive on stone: the first feature fails, the clay after it must not be placed
    let tall = map(&[
        ("type", s("minecraft:simple_block")),
        (
            "to_place",
            map(&[
                ("id", s("minecraft:tall_grass")),
                ("properties", map(&[("half", s("lower"))])),
            ]),
        ),
    ]);
    let f = compile(&map(&[
        ("type", s("minecraft:sequence")),
        (
            "features",
            l(vec![placed(tall.clone()), placed(simple("minecraft:clay"))]),
        ),
    ]));
    let w = world("minecraft:stone");
    let (r, _) = run(&f, &w, &[]);
    assert!(!r);
    assert_eq!(at(&w, POS), e.air, "the second feature did not run");
    // on dirt both run and the sequence succeeds (the clay replaces the lower half of the grass)
    let w = world("minecraft:dirt");
    let (r, _) = run(&f, &w, &[]);
    assert!(r);
    assert_eq!(at(&w, POS), state_of(e, "minecraft:clay"));
}

#[test]
fn simple_selector_and_sequence_decline_empty_lists_without_panicking() {
    let f = compile(&map(&[
        ("type", s("minecraft:simple_random_selector")),
        ("features", l(vec![])),
    ]));
    let w = world("minecraft:dirt");
    let ctx = FeatureCtx::new(env(), &w, None);
    assert!(
        f.place(&ctx, &mut ScriptedRandom::new(&[0]), POS).is_err(),
        "nextInt(0) throws in vanilla"
    );
    let seq = compile(&map(&[("type", s("minecraft:sequence")), ("features", l(vec![]))]));
    assert!(seq.place(&ctx, &mut ScriptedRandom::new(&[]), POS).unwrap());
}

#[test]
fn nested_placed_features_run_their_modifiers_on_the_shared_random() {
    // `count 3` places the clay three times: three block writes (two trace records each: section write + region event)
    let counted = map(&[
        ("feature", simple("minecraft:clay")),
        (
            "placement",
            l(vec![map(&[("type", s("minecraft:count")), ("count", Value::I32(3))])]),
        ),
    ]);
    let f = compile(&map(&[
        ("type", s("minecraft:sequence")),
        ("features", l(vec![counted])),
    ]));
    let w = world("minecraft:dirt");
    w.begin_write_trace(false);
    let (r, _) = run(&f, &w, &[]);
    assert!(r);
    assert_eq!(
        w.take_write_trace().unwrap().count,
        6,
        "nested-modifiers-ignored would write once (2 records)"
    );
}

#[test]
fn nested_named_placed_features_resolve_through_the_image() {
    // a named placed feature of the real image inside a selector; compile resolves it (and its configured feature)
    let names = ["minecraft:patch_grass_plain", "minecraft:flower_default"];
    for n in names {
        let f = compile(&map(&[("type", s("minecraft:sequence")), ("features", l(vec![s(n)]))]));
        assert!(matches!(f, Implemented::Veg(_)));
    }
}

// ----------------------------------------------------------------------------------------------------------------
// simple_block
// ----------------------------------------------------------------------------------------------------------------

fn lilac() -> Implemented {
    compile(&map(&[
        ("type", s("minecraft:simple_block")),
        (
            "to_place",
            map(&[
                ("id", s("minecraft:lilac")),
                ("properties", map(&[("half", s("lower"))])),
            ]),
        ),
    ]))
}

#[test]
fn double_plant_writes_both_halves_when_the_block_above_is_free() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let f = lilac();
    assert!(run(&f, &w, &[]).0);
    assert_eq!(at(&w, POS), st("minecraft:lilac", &[("half", "lower")]));
    assert_eq!(
        at(&w, POS.above()),
        st("minecraft:lilac", &[("half", "upper")]),
        "simple-block-double-plant-lower-only"
    );
    // a solid block above: nothing is placed (`simple-block-double-plant-ignores-above`)
    w = world("minecraft:dirt");
    w.set_state(POS.above(), state_of(e, "minecraft:stone")).unwrap();
    assert!(!run(&f, &w, &[]).0);
    assert_eq!(at(&w, POS), e.air);
}

#[test]
fn simple_block_needs_the_block_to_survive() {
    // tall grass on stone: `supports_vegetation` does not hold, so nothing is written (`simple-block-ignores-survive`)
    let f = compile(&map(&[
        ("type", s("minecraft:simple_block")),
        ("to_place", state_value("minecraft:short_grass")),
    ]));
    let w = world("minecraft:stone");
    assert!(!run(&f, &w, &[]).0);
    assert_eq!(at(&w, POS), env().air);
    let w = world("minecraft:dirt");
    assert!(run(&f, &w, &[]).0);
    assert_eq!(at(&w, POS), state_of(env(), "minecraft:short_grass"));
}

#[test]
fn simple_block_schedules_a_tick_of_the_placed_block_only_when_asked() {
    let e = env();
    for (flag, ticks) in [(true, 1usize), (false, 0)] {
        let f = compile(&map(&[
            ("type", s("minecraft:simple_block")),
            ("schedule_tick", Value::Bool(flag)),
            ("to_place", state_value("minecraft:closed_eyeblossom")),
        ]));
        let w = world("minecraft:dirt");
        assert!(run(&f, &w, &[]).0);
        let (bytes, _) = w.encode_diff(0).unwrap();
        assert_eq!(
            parse_diff(&bytes).chunks[4].block_ticks.len(),
            ticks,
            "schedule_tick = {flag}"
        );
        let _ = e;
    }
}

#[test]
fn simple_block_omitted_schedule_tick_creates_no_tick() {
    let f = compile(&simple("minecraft:closed_eyeblossom"));
    let w = world("minecraft:dirt");
    assert!(run(&f, &w, &[]).0);
    let diff = parse_diff(&w.encode_diff(0).unwrap().0);
    assert!(diff.chunks.iter().all(|c| c.block_ticks.is_empty()));
}

#[test]
fn simple_block_tick_uses_the_placed_block_registry_id() {
    let e = env();
    let f = compile(&map(&[
        ("type", s("minecraft:simple_block")),
        ("schedule_tick", Value::Bool(true)),
        ("to_place", state_value("minecraft:closed_eyeblossom")),
    ]));
    let w = world("minecraft:dirt");
    assert!(run(&f, &w, &[]).0);
    let bytes = w.encode_diff(0).unwrap().0;
    let parsed = parse_diff(&bytes);
    let tick = parsed.chunks[4].block_ticks.first().expect("one block tick");
    let placed_state = state_of(e, "minecraft:closed_eyeblossom");
    let block = e.state(placed_state).unwrap().block;
    assert_eq!(tick.0, e.ir.blocks.blocks[block as usize].registry_id);
}

// ----------------------------------------------------------------------------------------------------------------
// block_column
// ----------------------------------------------------------------------------------------------------------------

fn column(layers: Vec<(i32, &str)>, tip: bool) -> Implemented {
    compile(&map(&[
        ("type", s("minecraft:block_column")),
        ("direction", s("up")),
        ("prioritize_tip", Value::Bool(tip)),
        (
            "allowed_placement",
            map(&[("type", s("minecraft:matching_blocks")), ("blocks", s("minecraft:air"))]),
        ),
        (
            "layers",
            l(layers
                .into_iter()
                .map(|(h, id)| map(&[("height", Value::I32(h)), ("provider", state_value(id))]))
                .collect()),
        ),
    ]))
}

#[test]
fn column_tests_the_blocks_after_the_origin_not_the_origin() {
    // the predicate is tested from origin + direction: a stone at y 65 stops the column before it starts
    let e = env();
    let mut w = world("minecraft:dirt");
    w.set_state(POS.above(), state_of(e, "minecraft:stone")).unwrap();
    let f = column(vec![(3, "minecraft:clay")], false);
    assert!(run(&f, &w, &[]).0, "the feature still reports true");
    assert_eq!(
        at(&w, POS),
        e.air,
        "column-test-starts-at-origin: the first block is truncated away"
    );
}

#[test]
fn column_truncates_from_the_tip_layer_first_when_prioritizing_the_tip() {
    let e = env();
    for (tip, bottom, top) in [
        (true, "minecraft:sand", "minecraft:sand"),
        (false, "minecraft:clay", "minecraft:clay"),
    ] {
        let mut w = world("minecraft:dirt");
        // probes 65, 66 pass, 67 is stone: total 4, blocked at k = 2, two blocks are cut
        w.set_state(BlockPos::new(4, 67, 4), state_of(e, "minecraft:stone"))
            .unwrap();
        let f = column(vec![(2, "minecraft:clay"), (2, "minecraft:sand")], tip);
        assert!(run(&f, &w, &[]).0);
        assert_eq!(at(&w, POS), state_of(e, bottom), "tip = {tip}");
        assert_eq!(at(&w, POS.above()), state_of(e, top), "tip = {tip}");
    }
}

#[test]
fn block_column_with_total_one_places_one_block() {
    let e = env();
    let w = world("minecraft:dirt");
    let f = column(vec![(1, "minecraft:clay")], false);
    assert!(run(&f, &w, &[]).0);
    assert_eq!(at(&w, POS), state_of(e, "minecraft:clay"));
}

#[test]
fn column_writes_with_flags_two_in_layer_order() {
    let e = env();
    let w = world("minecraft:dirt");
    w.begin_write_trace(true);
    let f = column(vec![(1, "minecraft:clay"), (1, "minecraft:sand")], true);
    assert!(run(&f, &w, &[]).0);
    let events = w.take_write_trace().unwrap().events.unwrap();
    let flags: Vec<i32> = events
        .iter()
        .filter(|x| x.flags & 0x1000 != 0)
        .map(|x| x.flags & 0xfff)
        .collect();
    assert_eq!(flags, vec![2, 2], "column-flags-three");
    assert_eq!(at(&w, POS), state_of(e, "minecraft:clay"));
    assert_eq!(at(&w, POS.above()), state_of(e, "minecraft:sand"));
}

// ----------------------------------------------------------------------------------------------------------------
// block state providers
// ----------------------------------------------------------------------------------------------------------------

fn bsp(v: Value) -> Bsp {
    Bsp::compile(env(), &v).expect("config").expect("implemented")
}

fn state_of_provider(p: &Bsp, w: &SnapshotWorld, raws: &[i32]) -> (StateId, u64) {
    let ctx = FeatureCtx::new(env(), w, None);
    let mut rng = ScriptedRandom::new(raws);
    let r = p.state(&ctx, &mut rng, POS).expect("state");
    (r, rng.draws)
}

#[test]
fn weighted_provider_draws_once_and_picks_by_cumulative_weight() {
    let e = env();
    let p = bsp(map(&[
        ("type", s("minecraft:weighted")),
        (
            "entries",
            l(vec![
                map(&[("data", s("minecraft:clay")), ("weight", Value::I32(1))]),
                map(&[("data", s("minecraft:sand")), ("weight", Value::I32(3))]),
            ]),
        ),
    ]));
    let w = world("minecraft:dirt");
    assert_eq!(state_of_provider(&p, &w, &[0]), (state_of(e, "minecraft:clay"), 1));
    assert_eq!(
        state_of_provider(&p, &w, &[1 << 29]),
        (state_of(e, "minecraft:sand"), 1),
        "bsp-weighted-first"
    );
}

#[test]
fn weighted_state_provider_rejects_all_zero_weights_like_vanilla_codec() {
    let value = map(&[
        ("type", s("minecraft:weighted")),
        (
            "entries",
            l(vec![
                map(&[("data", s("minecraft:clay")), ("weight", Value::I32(0))]),
                map(&[("data", s("minecraft:sand")), ("weight", Value::I32(0))]),
            ]),
        ),
    ]);
    assert!(Bsp::compile(env(), &value).is_err());
}

#[test]
fn matching_block_tag_rejects_hash_prefix_at_compile_time() {
    let value = map(&[
        ("type", s("minecraft:matching_block_tag")),
        ("tag", s("#minecraft:logs")),
    ]);
    assert!(matches!(
        crate::features::exec::predicate::Pred::compile(env(), &value),
        Err(crate::features::exec::ExecError::Config(_))
    ));
}

#[test]
fn random_block_provider_picks_by_nextint_of_the_list() {
    let e = env();
    let p = bsp(map(&[
        ("type", s("minecraft:random_block")),
        (
            "blocks",
            l(vec![s("minecraft:clay"), s("minecraft:sand"), s("minecraft:gravel")]),
        ),
    ]));
    let w = world("minecraft:dirt");
    assert_eq!(
        state_of_provider(&p, &w, &[0]),
        (state_of(e, "minecraft:clay"), 1),
        "bsp-random-pick-last"
    );
    assert_eq!(state_of_provider(&p, &w, &[2]), (state_of(e, "minecraft:gravel"), 1));
}

#[test]
fn rotated_provider_draws_the_direction_before_the_inner_provider() {
    let e = env();
    let p = bsp(map(&[
        ("type", s("minecraft:rotated")),
        (
            "state",
            map(&[
                ("type", s("minecraft:weighted")),
                (
                    "entries",
                    l(vec![
                        map(&[("data", s("minecraft:oak_log")), ("weight", Value::I32(1))]),
                        map(&[("data", s("minecraft:spruce_log")), ("weight", Value::I32(1))]),
                    ]),
                ),
            ]),
        ),
    ]));
    let w = world("minecraft:dirt");
    // first draw: Direction.getRandom = nextInt(6) = 0 -> DOWN (axis y); second: nextInt(2) -> index 1 (spruce)
    let (state, draws) = state_of_provider(&p, &w, &[0, 1 << 30]);
    assert_eq!(draws, 2);
    assert_eq!(
        state,
        st("minecraft:spruce_log", &[("axis", "y")]),
        "bsp-rotated-state-first"
    );
    let _ = e;
}

#[test]
fn randomized_int_draws_only_for_a_property_the_state_has() {
    let e = env();
    let make = |source: Value| {
        bsp(map(&[
            ("type", s("minecraft:randomized_int")),
            ("property", s("pickles")),
            ("source", source),
            (
                "values",
                map(&[
                    ("type", s("minecraft:uniform")),
                    ("min_inclusive", Value::I32(1)),
                    ("max_inclusive", Value::I32(4)),
                ]),
            ),
        ]))
    };
    let w = world("minecraft:dirt");
    let with = make(map(&[
        ("id", s("minecraft:sea_pickle")),
        ("properties", map(&[("pickles", s("1")), ("waterlogged", s("true"))])),
    ]));
    let (state, draws) = state_of_provider(&with, &w, &[1 << 30]);
    assert_eq!(
        state,
        st("minecraft:sea_pickle", &[("pickles", "3"), ("waterlogged", "true")]),
        "nextInt(4) = 2 -> 1 + 2"
    );
    assert_eq!(draws, 1);
    let without = make(state_value("minecraft:clay"));
    assert_eq!(
        state_of_provider(&without, &w, &[]),
        (state_of(e, "minecraft:clay"), 0),
        "bsp-randomized-int-always-draws"
    );
}

#[test]
fn rule_based_provider_falls_through_a_rule_whose_provider_yields_nothing() {
    let e = env();
    let p = bsp(map(&[
        ("type", s("minecraft:rule_based")),
        ("fallback", s_state("minecraft:clay")),
        (
            "rules",
            l(vec![map(&[
                ("if_true", map(&[("type", s("minecraft:true"))])),
                (
                    "then",
                    map(&[("type", s("minecraft:random_block")), ("blocks", l(vec![]))]),
                ),
            ])]),
        ),
    ]));
    let w = world("minecraft:dirt");
    let ctx = FeatureCtx::new(e, &w, None);
    let got = p.optional_state(&ctx, &mut ScriptedRandom::new(&[]), POS).unwrap();
    assert_eq!(got, Some(state_of(e, "minecraft:clay")), "bsp-rule-no-fallthrough");
}

fn s_state(id: &str) -> Value {
    state_value(id)
}

#[test]
fn noise_index_maps_minus_one_to_one_onto_the_list() {
    let (a, b, c, d) = (1u16, 2u16, 3u16, 4u16);
    let list = [a, b, c, d];
    // (1 + 0.2) / 2 * 4 = 2.4 -> index 2; without the halving it would be 0.2 * 4 -> index 0
    assert_eq!(index_by_noise_for_tests(&list, 0.2), c, "bsp-noise-no-halving");
    assert_eq!(index_by_noise_for_tests(&list, -1.0), a);
    assert_eq!(
        index_by_noise_for_tests(&list, 1.0),
        d,
        "clamped below 1 so the index stays inside the list"
    );
}

#[test]
fn noise_index_divides_the_signed_noise_range_by_exactly_two() {
    let list = [1u16, 2, 3, 4];
    assert_eq!(index_by_noise_for_tests(&list, 0.9), 4);
    assert_eq!(index_by_noise_for_tests(&list, 1.0), 4);
    let short = [1u16, 2, 3];
    assert_eq!(index_by_noise_for_tests(&short, 0.34), 3, "bsp-noise-div");
}

#[test]
fn dual_noise_variety_includes_its_maximum() {
    // clampedMap(0.9, -1, 1, 1, 3 + 1) = 3.85 -> 3 states in play; with an exclusive maximum it would be 2
    assert_eq!(dual_count_for_tests(0.9, (1, 3)), 3, "bsp-dual-variety-max-exclusive");
    assert_eq!(dual_count_for_tests(-1.0, (1, 3)), 1);
}

#[test]
fn noise_threshold_provider_draws_a_float_then_a_pick_for_the_high_branch() {
    let e = env();
    let p = bsp(map(&[
        ("type", s("minecraft:noise_threshold")),
        (
            "noise",
            map(&[
                ("base_octave", Value::I32(0)),
                ("base_amplitude", Value::F64(0.955388882960065)),
            ]),
        ),
        ("scale", Value::F32(0.0001)),
        ("seed", Value::I64(2345)),
        // every position of the test is above this threshold (the noise at ~0 is near 0)
        ("threshold", Value::F32(-1.0)),
        ("high_chance", Value::F32(0.5)),
        ("default_state", s("minecraft:clay")),
        ("low_states", l(vec![s("minecraft:gravel")])),
        ("high_states", l(vec![s("minecraft:sand")])),
    ]));
    let w = world("minecraft:dirt");
    assert_eq!(
        state_of_provider(&p, &w, &[float_raw(0.25), 0]),
        (state_of(e, "minecraft:sand"), 2),
        "bsp-threshold-chance-inverted"
    );
    assert_eq!(
        state_of_provider(&p, &w, &[float_raw(0.75)]),
        (state_of(e, "minecraft:clay"), 1)
    );
}

// ----------------------------------------------------------------------------------------------------------------
// canSurvive rules
// ----------------------------------------------------------------------------------------------------------------

fn survives(w: &SnapshotWorld, state: StateId, pos: BlockPos) -> bool {
    let ctx = FeatureCtx::new(env(), w, None);
    can_survive(&ctx, state, pos).expect("rule")
}

fn put(w: &mut SnapshotWorld, pos: BlockPos, state: StateId) {
    w.set_state(pos, state).expect("set");
}

#[test]
fn double_plant_upper_needs_the_lower_half_of_the_same_block() {
    let mut w = world("minecraft:dirt");
    let upper = st("minecraft:tall_grass", &[("half", "upper")]);
    put(&mut w, POS, st("minecraft:tall_grass", &[("half", "lower")]));
    assert!(survives(&w, upper, POS.above()));
    put(&mut w, POS, st("minecraft:lilac", &[("half", "lower")]));
    assert!(!survives(&w, upper, POS.above()), "survive-double-upper-ignores-block");
    // the lower half needs the vegetation tag below
    assert!(survives(
        &w,
        st("minecraft:tall_grass", &[("half", "lower")]),
        BlockPos::new(8, 64, 8)
    ));
}

#[test]
fn lily_pad_needs_water_below_and_a_free_fluid_position() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let pad = state_of(e, "minecraft:lily_pad");
    let below = POS.below();
    put(&mut w, below, st("minecraft:water", &[("level", "0")]));
    assert!(survives(&w, pad, POS), "source water below, air at the pad");
    put(&mut w, POS, st("minecraft:water", &[("level", "0")]));
    assert!(
        !survives(&w, pad, POS),
        "survive-lily-pad-fluid-above-ignored: water at the pad's own position"
    );
    put(&mut w, POS, e.air);
    put(&mut w, below, st("minecraft:water", &[("level", "1")]));
    assert!(
        !survives(&w, pad, POS),
        "survive-lily-pad-allows-flowing: flowing water does not support a pad"
    );
    put(&mut w, below, state_of(e, "minecraft:ice"));
    assert!(
        survives(&w, pad, POS),
        "ice supports it through the block tag when the position is free"
    );
}

#[test]
fn seagrass_needs_a_sturdy_top_face_that_is_not_magma() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let grass = state_of(e, "minecraft:seagrass");
    put(&mut w, POS.below(), state_of(e, "minecraft:sand"));
    assert!(survives(&w, grass, POS));
    put(&mut w, POS.below(), state_of(e, "minecraft:magma_block"));
    assert!(!survives(&w, grass, POS), "survive-seagrass-ignores-tag");
    // tall seagrass (lower) additionally needs a full water block at its own position
    put(&mut w, POS.below(), state_of(e, "minecraft:sand"));
    let tall = st("minecraft:tall_seagrass", &[("half", "lower")]);
    assert!(!survives(&w, tall, POS), "survive-tall-seagrass-no-water");
    put(&mut w, POS, st("minecraft:water", &[("level", "0")]));
    assert!(survives(&w, tall, POS));
}

#[test]
fn sea_pickle_needs_a_collision_top_face_or_a_sturdy_one() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let pickle = st("minecraft:sea_pickle", &[("pickles", "1"), ("waterlogged", "true")]);
    assert!(survives(&w, pickle, POS));
    // a fence post has a collision face at its top (it is 1.5 high) that is not a full sturdy face
    put(
        &mut w,
        POS.below(),
        st(
            "minecraft:oak_fence",
            &[
                ("east", "false"),
                ("north", "false"),
                ("south", "false"),
                ("waterlogged", "false"),
                ("west", "false"),
            ],
        ),
    );
    assert!(survives(&w, pickle, POS), "survive-sea-pickle-sturdy-only");
    put(&mut w, POS.below(), e.air);
    assert!(!survives(&w, pickle, POS));
}

#[test]
fn carpet_needs_a_non_air_block_below_not_a_solid_one() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let carpet = state_of(e, "minecraft:moss_carpet");
    put(&mut w, POS.below(), st("minecraft:water", &[("level", "0")]));
    assert!(
        survives(&w, carpet, POS),
        "survive-carpet-needs-solid: water is not air and not solid"
    );
    put(&mut w, POS.below(), e.air);
    assert!(!survives(&w, carpet, POS));
}

#[test]
fn leaf_litter_needs_a_full_sturdy_face_below() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let litter = state_of(e, "minecraft:leaf_litter");
    assert!(survives(&w, litter, POS));
    // a fence post has a CENTER sturdy top face but no full one
    put(
        &mut w,
        POS.below(),
        st(
            "minecraft:oak_fence",
            &[
                ("east", "false"),
                ("north", "false"),
                ("south", "false"),
                ("waterlogged", "false"),
                ("west", "false"),
            ],
        ),
    );
    assert!(!survives(&w, litter, POS), "survive-leaf-litter-center");
}

#[test]
fn mossy_carpet_base_needs_a_block_and_a_topper_needs_a_base_carpet() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let base = state_with(
        e,
        "minecraft:pale_moss_carpet",
        &[
            ("bottom", "true"),
            ("east", "none"),
            ("north", "none"),
            ("south", "none"),
            ("west", "none"),
        ],
    );
    let topper = state_with(
        e,
        "minecraft:pale_moss_carpet",
        &[
            ("bottom", "false"),
            ("east", "low"),
            ("north", "none"),
            ("south", "none"),
            ("west", "none"),
        ],
    );
    assert!(survives(&w, base, POS));
    assert!(
        !survives(&w, topper, POS),
        "a topper needs a base carpet below, dirt is not one (survive-mossy-carpet-base-ignored)"
    );
    put(&mut w, POS, base);
    assert!(survives(&w, topper, POS.above()));
}

#[test]
fn hanging_roots_hang_from_the_block_above() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let roots = st("minecraft:hanging_roots", &[("waterlogged", "false")]);
    assert!(
        !survives(&w, roots, POS),
        "dirt is below, air above: survive-hanging-roots-below"
    );
    put(&mut w, POS.above(), state_of(e, "minecraft:dirt"));
    assert!(survives(&w, roots, POS));
}

#[test]
fn spore_blossom_needs_a_center_support_above_and_no_water() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let blossom = state_of(e, "minecraft:spore_blossom");
    put(&mut w, POS.above(), state_of(e, "minecraft:dirt"));
    assert!(survives(&w, blossom, POS));
    put(&mut w, POS, st("minecraft:water", &[("level", "0")]));
    assert!(!survives(&w, blossom, POS), "survive-spore-blossom-allows-water");
}

#[test]
fn wall_corals_look_at_the_block_behind_them() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let coral = st(
        "minecraft:tube_coral_wall_fan",
        &[("facing", "north"), ("waterlogged", "true")],
    );
    // facing north: the support is the block to the south, the floor below does not count
    assert!(!survives(&w, coral, POS), "survive-coral-wall-ignores-facing");
    put(
        &mut w,
        POS.relative(crate::features::dir::Direction::South),
        state_of(e, "minecraft:stone"),
    );
    assert!(survives(&w, coral, POS));
}

#[test]
fn cactus_flower_accepts_the_override_tag_or_a_center_support() {
    let e = env();
    let mut w = world("minecraft:dirt");
    let flower = state_of(e, "minecraft:cactus_flower");
    put(&mut w, POS.below(), st("minecraft:cactus", &[("age", "0")]));
    // a cactus has no sturdy top face: only the tag lets the flower sit on it
    assert!(survives(&w, flower, POS), "survive-cactus-flower-no-override");
    put(&mut w, POS.below(), state_of(e, "minecraft:glass"));
    assert!(survives(&w, flower, POS), "a center-sturdy glass block supports it too");
    put(&mut w, POS.below(), e.air);
    assert!(!survives(&w, flower, POS));
}

#[test]
fn mushroom_survives_on_the_override_blocks_and_declines_nothing_else() {
    // the oracle reads the real light engine: 15 everywhere (no chunk of the window is lit), so only the
    // `overrides_mushroom_light_requirement` blocks carry a mushroom (`wp6-mushroom-brightness-zero`)
    let e = env();
    let mut w = world("minecraft:dirt");
    let m = state_of(e, "minecraft:brown_mushroom");
    assert!(!survives(&w, m, POS));
    put(&mut w, POS.below(), state_of(e, "minecraft:podzol"));
    assert!(survives(&w, m, POS));
    let above_world = BlockPos::new(POS.x, w.min_y() + w.height(), POS.z);
    // Void air below the mushroom short-circuits the brightness check.
    assert!(!survives(&w, m, above_world.above()));
    // Solid support in the top build layer makes the rule read brightness outside the build height.
    put(&mut w, above_world.below(), state_of(e, "minecraft:dirt"));
    let ctx = FeatureCtx::new(e, &w, None);
    assert!(matches!(
        can_survive(&ctx, m, above_world),
        Err(ExecError::Unsupported(_))
    ));
}

#[allow(dead_code)]
fn unused(_: &ExecEnv) {}
