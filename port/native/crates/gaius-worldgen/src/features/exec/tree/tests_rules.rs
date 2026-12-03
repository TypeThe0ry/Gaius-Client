//! Behavioural tests of single vanilla rules of the tree stage. Every expected value below is derived from the 26.3
//! vanilla source (decompiled `client-named.jar`; the class and method are named on each test), never from the output
//! of this kernel. Each test drives the real kernel code (`update_shape`, `update_shape_at_edge`, `Feature.place`) on a
//! small hand-built neighbourhood of an unlit WP3 proto-chunk frame.

use super::place::{Sets, TreeCfg, P};
use super::shared::{default_state, with_prop, Lvl};
use super::testing::env5;
use super::tests::frame_bytes;
use crate::features::dir::Direction;
use crate::features::exec::env::StateId;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
use crate::features::exec::trees::Wp5Feature;
use crate::features::exec::world::SnapshotWorld;
use crate::features::pos::BlockPos;
use crate::features::random::WorldgenRandom;
use crate::features::value::Value;
use gaius_noise::random::RandomKind;

/// An unlit proto-chunk window centred on chunk (0, 0); the tests write only inside that chunk.
fn world() -> SnapshotWorld {
    let w = SnapshotWorld::decode(&frame_bytes("chunk-12345-0-0.fsn1"), env5()).unwrap();
    assert!(!w.has_lit_chunk());
    w
}

/// A state by block name and properties: the exact state when `props` names every property of the block, else the
/// tree default table with each given property set by name.
fn st(name: &str, props: &[(&str, &str)]) -> StateId {
    let env = env5();
    let block = env.block_index(name).unwrap();
    if let Some(id) = env.ir.blocks.state_id(block as usize, props) {
        return StateId::try_from(id).unwrap();
    }
    let mut s = default_state(env, name).unwrap();
    for (k, v) in props {
        s = with_prop(env, s, k, v).unwrap();
    }
    s
}

/// The value of the configured feature `name` of the WP5 image.
fn configured(name: &str) -> Value {
    env5()
        .ir
        .programs
        .nodes
        .iter()
        .find(|n| n.kind != crate::features::program::ProgramKind::Placed && n.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no configured feature {name}"))
        .value
        .clone()
}

fn compile(value: &Value) -> Implemented {
    match FeatureSlot::compile(env5(), value) {
        FeatureSlot::Implemented(f) => f,
        FeatureSlot::NotImplemented(t) => panic!("not implemented: {t}"),
        FeatureSlot::Broken(e) => panic!("broken: {e}"),
    }
}

fn oak() -> TreeCfg {
    match compile(&configured("minecraft:oak")) {
        Implemented::Wp5(Wp5Feature::Tree(t)) => *t,
        other => panic!("minecraft:oak compiled to {other:?}"),
    }
}

/// Runs `f` with a tree placement context (the `minecraft:oak` configuration supplies the shared tag sets).
fn with_p<T>(world: &SnapshotWorld, f: impl FnOnce(&mut P<'_, WorldgenRandom>) -> T) -> T {
    let env = env5();
    let cfg = oak();
    let ctx = FeatureCtx::new(env, world, None);
    let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 0);
    let mut p = P {
        lv: Lvl { f: &ctx, sh: &cfg.sh },
        rng: &mut rng,
        cfg: &cfg,
        sets: Sets::default(),
    };
    f(&mut p)
}

/// `name[prop=value,...]` of a state, for assertion messages.
fn name_of(s: StateId) -> String {
    let env = env5();
    let blocks = &env.ir.blocks;
    let Some(state) = blocks.state(u32::from(s)) else {
        return format!("<state {s}>");
    };
    let block = &blocks.blocks[state.block_index as usize];
    let props: Vec<String> = block
        .properties
        .iter()
        .zip(blocks.property_values(state))
        .map(|(p, &v)| format!("{}={}", p.name, p.values[v as usize]))
        .collect();
    format!("{}[{}]", block.name, props.join(","))
}

const AT: BlockPos = BlockPos::new(8, 100, 8);

// ------------------------------------------------------------------------------------------------ updateShape rules

/// `SnowyBlock.updateShape`: only `directionToNeighbour == UP` sets `snowy` from `isSnowySetting(neighbourState)`
/// (`#minecraft:snow`); every other direction is `BlockBehaviour.updateShape`, the identity.
#[test]
fn snowy_block_takes_snowy_only_from_the_neighbour_above() {
    let w = world();
    let (plain, snowy) = (
        st("minecraft:grass_block", &[("snowy", "false")]),
        st("minecraft:grass_block", &[("snowy", "true")]),
    );
    let snow = st("minecraft:snow_block", &[]);
    let air = env5().air;
    with_p(&w, |p| {
        for dir in [
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
            Direction::Down,
        ] {
            let got = super::update::update_shape(p, plain, dir, AT.relative(dir), snow, AT).unwrap();
            assert_eq!(
                got,
                plain,
                "snow block {dir:?} of grass must not make it snowy: got {}",
                name_of(got)
            );
            let got = super::update::update_shape(p, snowy, dir, AT.relative(dir), air, AT).unwrap();
            assert_eq!(
                got,
                snowy,
                "air {dir:?} of snowy grass must keep snowy=true: got {}",
                name_of(got)
            );
        }
        let up = super::update::update_shape(p, plain, Direction::Up, AT.above(), snow, AT).unwrap();
        assert_eq!(up, snowy, "snow block above grass makes it snowy: got {}", name_of(up));
        let up = super::update::update_shape(p, snowy, Direction::Up, AT.above(), air, AT).unwrap();
        assert_eq!(up, plain, "air above snowy grass clears snowy: got {}", name_of(up));
    });
}

/// `ShelfMushroomBlock.updateShape`: `directionToNeighbour == facing.getOpposite() && !canSurvive` is air, where
/// `canSurvive` asks the block at `pos.relative(facing.getOpposite())` for a sturdy `facing` face.
#[test]
fn shelf_mushroom_drops_when_its_support_behind_is_gone() {
    let mut w = world();
    let shelf = st("minecraft:shelf_mushroom", &[("facing", "north")]);
    let behind = AT.relative(Direction::South);
    let air = env5().air;
    w.set_state(behind, air).unwrap();
    with_p(&w, |p| {
        let got = super::update::update_shape(p, shelf, Direction::South, behind, air, AT).unwrap();
        assert_eq!(
            got,
            air,
            "north-facing shelf mushroom without support to the south must become air, got {}",
            name_of(got)
        );
        // any other direction is the identity, even without support
        let got =
            super::update::update_shape(p, shelf, Direction::North, AT.relative(Direction::North), air, AT).unwrap();
        assert_eq!(
            got,
            shelf,
            "update from the north keeps the shelf mushroom, got {}",
            name_of(got)
        );
    });
    w.set_state(behind, st("minecraft:stone", &[])).unwrap();
    with_p(&w, |p| {
        let stone = st("minecraft:stone", &[]);
        let got = super::update::update_shape(p, shelf, Direction::South, behind, stone, AT).unwrap();
        assert_eq!(
            got,
            shelf,
            "stone behind supports the shelf mushroom, got {}",
            name_of(got)
        );
    });
}

/// `BambooStalkBlock.updateShape`: invalid support queues a block tick but preserves the state; a taller stalk above
/// advances AGE once. Expected states and the tick are taken from the decompiled 26.3 methods, not kernel output.
#[test]
fn bamboo_stalk_queues_invalid_support_tick_and_tracks_taller_stalk() {
    let env = env5();
    let bamboo0 = st("minecraft:bamboo", &[("age", "0"), ("leaves", "none"), ("stage", "0")]);
    let bamboo1 = st("minecraft:bamboo", &[("age", "1"), ("leaves", "none"), ("stage", "0")]);
    let air = env.air;
    let mut invalid = world();
    invalid.set_state(AT.below(), air).unwrap();
    with_p(&invalid, |p| {
        let got =
            super::update::update_shape(p, bamboo0, Direction::North, AT.relative(Direction::North), air, AT).unwrap();
        assert_eq!(
            got, bamboo0,
            "BambooStalkBlock.updateShape returns its state while tick is pending"
        );
    });
    let bamboo_block = env.state(bamboo0).unwrap().block as usize;
    let bamboo_id = env.ir.blocks.blocks[bamboo_block].registry_id;
    let tick = format!("T0 4 {bamboo_id} {} {} {} 3", AT.x, AT.y, AT.z);
    let diff = crate::features::exec::diff::canonical_text(&invalid.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line == tick),
        "missing vanilla delay-1 block tick: {diff}"
    );

    let dirt = st("minecraft:dirt", &[]);
    assert!(env
        .tag("minecraft:supports_bamboo")
        .unwrap()
        .contains(env.state(dirt).unwrap().block));
    let mut supported = world();
    supported.set_state(AT.below(), dirt).unwrap();
    supported.set_state(AT.above(), bamboo1).unwrap();
    with_p(&supported, |p| {
        let got = super::update::update_shape(p, bamboo0, Direction::Up, AT.above(), bamboo1, AT).unwrap();
        assert_eq!(
            got, bamboo1,
            "AGE cycles from zero when the bamboo neighbour above has AGE one"
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&supported.encode_diff(0).unwrap().0).unwrap();
    assert!(
        !diff.lines().any(|line| line.starts_with("T0 ")),
        "valid support must not schedule a block tick: {diff}"
    );
}

/// `BambooSaplingBlock.updateShape`: invalid support becomes air; an UP bamboo neighbour converts a supported sapling
/// to the default bamboo state. Expected transitions follow the decompiled method body.
#[test]
fn bamboo_sapling_drops_without_support_and_converts_below_bamboo() {
    let env = env5();
    let sapling = st("minecraft:bamboo_sapling", &[]);
    let air = env.air;
    let mut invalid = world();
    invalid.set_state(AT.below(), air).unwrap();
    with_p(&invalid, |p| {
        let got =
            super::update::update_shape(p, sapling, Direction::North, AT.relative(Direction::North), air, AT).unwrap();
        assert_eq!(got, air, "unsupported bamboo sapling is removed immediately");
    });

    let dirt = st("minecraft:dirt", &[]);
    let bamboo = st("minecraft:bamboo", &[("age", "0"), ("leaves", "none"), ("stage", "0")]);
    let default_bamboo = env.default_state(env.block_index("minecraft:bamboo").unwrap()).unwrap();
    let mut supported = world();
    supported.set_state(AT.below(), dirt).unwrap();
    with_p(&supported, |p| {
        let got = super::update::update_shape(p, sapling, Direction::Up, AT.above(), bamboo, AT).unwrap();
        assert_eq!(
            got, default_bamboo,
            "an upward bamboo neighbour replaces the sapling with default bamboo"
        );
        let got = super::update::update_shape(p, sapling, Direction::North, AT.relative(Direction::North), bamboo, AT)
            .unwrap();
        assert_eq!(
            got, sapling,
            "a non-upward bamboo neighbour leaves the sapling unchanged"
        );
    });
}

/// `CropBlock.canSurvive` calls `hasSufficientLight` before checking `#supports_crops`.
#[test]
fn crop_block_subclasses_check_raw_brightness_and_support() {
    let env = env5();
    let farmland = st("minecraft:farmland", &[]);
    let stone = st("minecraft:stone", &[]);
    let fixture = std::fs::read_to_string(
        crate::features::exec::testing::fixture_dir()
            .parent()
            .unwrap()
            .join("fixture.txt"),
    )
    .unwrap();
    let crop_supports: Vec<_> = fixture
        .lines()
        .filter(|line| line.starts_with("T minecraft:supports_crops "))
        .collect();
    assert_eq!(crop_supports, ["T minecraft:supports_crops minecraft:farmland"]);
    assert_eq!(
        env.ir.blocks.blocks[env.state(farmland).unwrap().block as usize].name,
        "minecraft:farmland"
    );
    assert_eq!(
        env.ir.blocks.blocks[env.state(stone).unwrap().block as usize].name,
        "minecraft:stone"
    );

    for name in [
        "minecraft:wheat",
        "minecraft:carrots",
        "minecraft:potatoes",
        "minecraft:beetroots",
        "minecraft:torchflower_crop",
    ] {
        let crop = st(name, &[]);
        let mut lit_frame = frame_bytes("chunk-12345-0-0.fsn1");
        lit_frame[46] |= 2; // FLR1 requested
        lit_frame[47] = 6; // first chunk INITIALIZE_LIGHT
        let mut supported = SnapshotWorld::decode(&lit_frame, env).unwrap();
        supported.set_state(AT.below(), farmland).unwrap();
        with_p(&supported, |p| {
            let got =
                super::update::update_shape(p, crop, Direction::North, AT.relative(Direction::North), env.air, AT)
                    .unwrap();
            assert_eq!(
                got, crop,
                "{name} must survive on farmland under the raw-brightness assumption"
            );
        });
        assert_eq!(&supported.core().brightness_reads, &[(AT, false)]);

        let mut unsupported = world();
        unsupported.set_state(AT.below(), stone).unwrap();
        with_p(&unsupported, |p| {
            let got =
                super::update::update_shape(p, crop, Direction::North, AT.relative(Direction::North), env.air, AT)
                    .unwrap();
            assert_eq!(got, env.air, "{name} must become air without #supports_crops");
        });
    }
}

#[test]
fn stem_shape_checks_support_without_reading_light() {
    let env = env5();
    let farmland = st("minecraft:farmland", &[]);
    let dirt = st("minecraft:dirt", &[]);
    let mut frame = frame_bytes("chunk-12345-0-0.fsn1");
    frame[46] |= 2; // FLR1 requested
    frame[47] = 6; // first chunk INITIALIZE_LIGHT
    for name in ["minecraft:melon_stem", "minecraft:pumpkin_stem"] {
        let stem = st(name, &[("age", "4")]);
        for (below, expected) in [(farmland, stem), (dirt, env.air)] {
            let mut snapshot = SnapshotWorld::decode(&frame, env).unwrap();
            snapshot.set_state(AT.below(), below).unwrap();
            with_p(&snapshot, |p| {
                assert_eq!(
                    super::update::update_shape(p, stem, Direction::North, AT.relative(Direction::North), env.air, AT)
                        .unwrap(),
                    expected
                );
            });
            assert!(snapshot.core().brightness_reads.is_empty());
        }
    }
}

/// `TrapDoorBlock.updateShape`: every neighbour change schedules water when the trapdoor is waterlogged.
#[test]
fn waterlogged_trapdoor_schedules_a_fluid_tick() {
    let env = env5();
    let trapdoor = st("minecraft:oak_trapdoor", &[("waterlogged", "true")]);
    let dry_trapdoor = st("minecraft:oak_trapdoor", &[("waterlogged", "false")]);
    let air = env.air;
    let wet = world();
    with_p(&wet, |p| {
        assert_eq!(
            super::update::update_shape(p, trapdoor, Direction::North, AT.relative(Direction::North), air, AT).unwrap(),
            trapdoor
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&wet.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T1 ")),
        "missing water tick: {diff}"
    );

    let dry = world();
    with_p(&dry, |p| {
        assert_eq!(
            super::update::update_shape(
                p,
                dry_trapdoor,
                Direction::North,
                AT.relative(Direction::North),
                air,
                AT
            )
            .unwrap(),
            dry_trapdoor
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&dry.encode_diff(0).unwrap().0).unwrap();
    assert!(
        !diff.lines().any(|line| line.starts_with("T1 ")),
        "dry trapdoor scheduled water: {diff}"
    );
}

/// `SpeleothemBlock.updateShape` schedules water even for a horizontal identity update.
#[test]
fn speleothem_horizontal_update_preserves_thickness_and_schedules_water() {
    use crate::features::exec::spring::FLUID_ID_WATER;
    use crate::features::exec::world::{Tick, PRIORITY_NORMAL};

    for name in ["minecraft:pointed_dripstone", "minecraft:sulfur_spike"] {
        let w = world();
        let wet = st(
            name,
            &[
                ("vertical_direction", "down"),
                ("thickness", "tip_merge"),
                ("waterlogged", "true"),
            ],
        );
        with_p(&w, |p| {
            let dir = Direction::North;
            let got = super::update::update_shape(p, wet, dir, AT.relative(dir), env5().air, AT).unwrap();
            assert_eq!(got, wet);
        });
        assert_eq!(
            w.core().new_fluid_ticks[4],
            [Tick {
                id: FLUID_ID_WATER,
                pos: AT,
                priority: PRIORITY_NORMAL
            }]
        );
        assert!(w.core().new_block_ticks[4].is_empty());
    }
}

/// Vertical updates use actual level state, and a suspended tip loses support by scheduling a block tick.
#[test]
fn pointed_dripstone_vertical_update_uses_live_state_and_pending_ticks() {
    use crate::features::exec::world::{Tick, TickKind, PRIORITY_NORMAL};

    let mut w = world();
    let dry = st(
        "minecraft:pointed_dripstone",
        &[
            ("vertical_direction", "down"),
            ("thickness", "base"),
            ("waterlogged", "false"),
        ],
    );
    let tip = with_prop(env5(), dry, "thickness", "tip").unwrap();
    let id = env5().ir.blocks.blocks[env5().state(dry).unwrap().block as usize].registry_id;
    let air = env5().air;
    let stone = st("minecraft:stone", &[]);
    w.set_state(AT.below(), air).unwrap();
    w.set_state(AT.above(), stone).unwrap();
    with_p(&w, |p| {
        let got = super::update::update_shape(p, dry, Direction::Up, AT.above(), air, AT).unwrap();
        assert_eq!(got, tip);
    });
    assert!(w.core().new_block_ticks[4].is_empty());

    w.set_state(AT.above(), air).unwrap();
    with_p(&w, |p| {
        let got = super::update::update_shape(p, dry, Direction::Up, AT.above(), air, AT).unwrap();
        assert_eq!(got, dry);
        let got = super::update::update_shape(p, dry, Direction::Down, AT.below(), air, AT).unwrap();
        assert_eq!(got, dry, "a newly scheduled block tick suppresses the thickness update");
    });
    assert_eq!(
        w.core().new_block_ticks[4],
        [Tick {
            id,
            pos: AT,
            priority: PRIORITY_NORMAL
        }]
    );

    let mut pending = world();
    pending.set_state(AT.below(), air).unwrap();
    pending.add_existing_tick(TickKind::Block, id, AT);
    with_p(&pending, |p| {
        let got = super::update::update_shape(p, dry, Direction::Down, AT.below(), air, AT).unwrap();
        assert_eq!(got, dry, "an input block tick also suppresses the thickness update");
    });
    assert!(pending.core().new_block_ticks[4].is_empty());
}

/// Without the tag in the canonical image, same-direction neighbours could affect thickness.
#[test]
fn pointed_dripstone_declines_when_speleothem_membership_is_unknown() {
    let mut w = world();
    let dry = st(
        "minecraft:pointed_dripstone",
        &[
            ("vertical_direction", "up"),
            ("thickness", "tip"),
            ("waterlogged", "false"),
        ],
    );
    w.set_state(AT.above(), dry).unwrap();
    with_p(&w, |p| {
        let result = super::update::update_shape(p, dry, Direction::Up, AT.above(), dry, AT);
        assert!(
            matches!(result, Err(crate::features::exec::ExecError::Unsupported(reason))
            if reason.contains("#minecraft:speleothems"))
        );
    });
}

/// `CampfireBlock.updateShape`: only the block below controls `signal_fire`; waterlogged campfires
/// schedule water for every neighbour update, and other directions preserve the current signal state.
#[test]
fn campfire_tracks_hay_below_and_waterlogged_ticks() {
    let env = env5();
    let hay = st("minecraft:hay_block", &[]);
    let stone = st("minecraft:stone", &[]);
    let air = env.air;
    let dry = st(
        "minecraft:campfire",
        &[("signal_fire", "false"), ("waterlogged", "false")],
    );
    let wet = st(
        "minecraft:campfire",
        &[("signal_fire", "false"), ("waterlogged", "true")],
    );

    let mut below_hay = world();
    below_hay.set_state(AT.below(), hay).unwrap();
    with_p(&below_hay, |p| {
        let got = super::update::update_shape(p, dry, Direction::Down, AT.below(), hay, AT).unwrap();
        assert_eq!(
            name_of(got),
            "minecraft:campfire[facing=north,lit=true,signal_fire=true,waterlogged=false]"
        );
    });

    let mut below_stone = world();
    below_stone.set_state(AT.below(), stone).unwrap();
    with_p(&below_stone, |p| {
        let got = super::update::update_shape(p, dry, Direction::Down, AT.below(), stone, AT).unwrap();
        assert_eq!(got, dry);
        let side =
            super::update::update_shape(p, dry, Direction::North, AT.relative(Direction::North), hay, AT).unwrap();
        assert_eq!(side, dry, "a side update must not inspect hay");
    });

    let wet_world = world();
    with_p(&wet_world, |p| {
        assert_eq!(
            super::update::update_shape(p, wet, Direction::East, AT.relative(Direction::East), air, AT,).unwrap(),
            wet
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&wet_world.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T1 ")),
        "missing campfire water tick: {diff}"
    );
}

/// `FarmlandBlock.updateShape`: a solid non-maintaining cover above queues a block tick; side changes do not.
#[test]
fn farmland_schedules_a_tick_only_for_an_invalid_cover_above() {
    let env = env5();
    let farmland = st("minecraft:farmland", &[("moisture", "0")]);
    let stone = st("minecraft:stone", &[]);
    let mut covered = world();
    covered.set_state(AT.above(), stone).unwrap();
    with_p(&covered, |p| {
        assert_eq!(
            super::update::update_shape(p, farmland, Direction::Up, AT.above(), stone, AT).unwrap(),
            farmland
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&covered.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T0 ")),
        "missing farmland block tick: {diff}"
    );

    let mut side = world();
    side.set_state(AT.above(), stone).unwrap();
    with_p(&side, |p| {
        assert_eq!(
            super::update::update_shape(p, farmland, Direction::North, AT.relative(Direction::North), stone, AT)
                .unwrap(),
            farmland
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&side.encode_diff(0).unwrap().0).unwrap();
    assert!(
        !diff.lines().any(|line| line.starts_with("T0 ")),
        "side update scheduled farmland tick: {diff}"
    );

    let gate = st("minecraft:oak_fence_gate", &[]);
    assert!(
        env.state(gate).unwrap().solid(),
        "closed oak gate is solid in the canonical image"
    );
    let mut maintained = world();
    maintained.set_state(AT.above(), gate).unwrap();
    with_p(&maintained, |p| {
        assert_eq!(
            super::update::update_shape(p, farmland, Direction::Up, AT.above(), gate, AT).unwrap(),
            farmland
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&maintained.encode_diff(0).unwrap().0).unwrap();
    assert!(
        !diff.lines().any(|line| line.starts_with("T0 ")),
        "maintains_farmland fence gate scheduled a block tick: {diff}"
    );
}

/// `BaseTorchBlock.updateShape`: standing torches survive only while the block below supports their center UP face.
#[test]
fn standing_torches_drop_without_center_support() {
    let env = env5();
    let stone = st("minecraft:stone", &[]);
    let air = env.air;
    assert!(crate::features::exec::veg::common::face_sturdy(
        env.state(stone).unwrap(),
        Direction::Up,
        crate::features::exec::veg::common::SUPPORT_CENTER
    ));
    for torch in [
        st("minecraft:torch", &[]),
        st("minecraft:redstone_torch", &[("lit", "true")]),
    ] {
        let mut unsupported = world();
        unsupported.set_state(AT.below(), air).unwrap();
        with_p(&unsupported, |p| {
            assert_eq!(
                super::update::update_shape(p, torch, Direction::Down, AT.below(), air, AT).unwrap(),
                air
            );
            assert_eq!(
                super::update::update_shape(p, torch, Direction::North, AT.relative(Direction::North), air, AT)
                    .unwrap(),
                torch,
                "horizontal neighbour updates do not drop standing torches"
            );
        });

        let mut supported = world();
        supported.set_state(AT.below(), stone).unwrap();
        with_p(&supported, |p| {
            assert_eq!(
                super::update::update_shape(p, torch, Direction::Down, AT.below(), stone, AT).unwrap(),
                torch
            );
        });
    }
}

/// `DryVegetationBlock` uses its own support tag; `CropBlock.mayPlaceOn` uses #supports_crops without a light check.
#[test]
fn dry_grasses_and_crops_use_their_vanilla_support_rules() {
    let env = env5();
    let air = env.air;
    let dirt = st("minecraft:coarse_dirt", &[]);
    assert!(env
        .tag("minecraft:supports_dry_vegetation")
        .unwrap()
        .contains(env.state(dirt).unwrap().block));
    for grass in [
        st("minecraft:short_dry_grass", &[]),
        st("minecraft:tall_dry_grass", &[]),
    ] {
        let mut unsupported = world();
        unsupported.set_state(AT.below(), air).unwrap();
        with_p(&unsupported, |p| {
            assert_eq!(
                super::update::update_shape(p, grass, Direction::Down, AT.below(), air, AT).unwrap(),
                air
            );
        });
        let mut supported = world();
        supported.set_state(AT.below(), dirt).unwrap();
        with_p(&supported, |p| {
            assert_eq!(
                super::update::update_shape(p, grass, Direction::Down, AT.below(), dirt, AT).unwrap(),
                grass
            );
        });
    }

    let crop = st("minecraft:wheat", &[("age", "0")]);
    let farmland = st("minecraft:farmland", &[("moisture", "0")]);
    let mut supported = world();
    supported.set_state(AT.below(), farmland).unwrap();
    with_p(&supported, |p| {
        assert_eq!(
            super::update::update_shape(p, crop, Direction::Down, AT.below(), farmland, AT).unwrap(),
            crop
        );
    });

    let mut unsupported = world();
    unsupported.set_state(AT.below(), air).unwrap();
    with_p(&unsupported, |p| {
        assert_eq!(
            super::update::update_shape(p, crop, Direction::Down, AT.below(), air, AT).unwrap(),
            air
        );
    });

    let dirt = st("minecraft:dirt", &[]);
    let mut unsupported_soil = world();
    unsupported_soil.set_state(AT.below(), dirt).unwrap();
    with_p(&unsupported_soil, |p| {
        assert_eq!(
            super::update::update_shape(p, crop, Direction::Down, AT.below(), dirt, AT).unwrap(),
            air,
            "vanilla supports_crops contains farmland, not generic dirt"
        );
    });
}

/// `SweetBerryBushBlock` inherits `VegetationBlock.updateShape`: each neighbour update checks `canSurvive`,
/// whose support is the `#supports_vegetation` tag.
#[test]
fn sweet_berry_bush_uses_vegetation_support_for_every_update_direction() {
    let env = env5();
    let berry = st("minecraft:sweet_berry_bush", &[("age", "2")]);
    let dirt = st("minecraft:coarse_dirt", &[]);
    let air = env.air;
    assert!(env
        .tag("minecraft:supports_vegetation")
        .unwrap()
        .contains(env.state(dirt).unwrap().block));

    let mut supported = world();
    supported.set_state(AT.below(), dirt).unwrap();
    with_p(&supported, |p| {
        assert_eq!(
            super::update::update_shape(p, berry, Direction::East, AT.relative(Direction::East), air, AT).unwrap(),
            berry,
            "a valid support preserves the bush on a horizontal neighbour update"
        );
    });

    let mut unsupported = world();
    unsupported.set_state(AT.below(), air).unwrap();
    with_p(&unsupported, |p| {
        assert_eq!(
            super::update::update_shape(p, berry, Direction::East, AT.relative(Direction::East), air, AT).unwrap(),
            air,
            "VegetationBlock removes SweetBerryBushBlock whenever canSurvive fails"
        );
    });
}

/// `MushroomBlock.canSurvive`: the vanilla override tag bypasses light; otherwise FEATURES raw brightness 15 fails the
/// `< 13` requirement even over a solid-render block. Expected results follow the decompiled method and light probe.
#[test]
fn small_mushroom_obeys_light_requirement_and_override_tag() {
    let env = env5();
    let mushroom = st("minecraft:red_mushroom", &[]);
    let stone = st("minecraft:stone", &[]);
    let mycelium = st("minecraft:mycelium", &[]);
    assert!(env
        .tag("minecraft:overrides_mushroom_light_requirement")
        .unwrap()
        .contains(env.state(mycelium).unwrap().block));
    let air = env.air;

    let mut bright = world();
    bright.set_state(AT.below(), stone).unwrap();
    with_p(&bright, |p| {
        assert_eq!(
            crate::features::exec::veg::survive::raw_brightness(p.lv.f, AT).unwrap(),
            15,
            "the FEATURES light probe records raw brightness 15 for unlit windows"
        );
        let got = super::update::update_shape(p, mushroom, Direction::Down, AT.below(), stone, AT).unwrap();
        assert_eq!(
            got, air,
            "bright solid support does not satisfy MushroomBlock.canSurvive"
        );
    });

    let mut override_support = world();
    override_support.set_state(AT.below(), mycelium).unwrap();
    with_p(&override_support, |p| {
        let got = super::update::update_shape(p, mushroom, Direction::Down, AT.below(), mycelium, AT).unwrap();
        assert_eq!(
            got, mushroom,
            "the override tag permits the mushroom at raw brightness 15"
        );
    });
}

/// `HugeMushroomBlock.updateShape`: `neighbourState.is(this)` sets the face property of `directionToNeighbour` to false;
/// a neighbour of another block keeps the state.
#[test]
fn huge_mushroom_hides_the_face_towards_the_same_block() {
    let w = world();
    let all = [
        ("up", "true"),
        ("down", "true"),
        ("north", "true"),
        ("south", "true"),
        ("west", "true"),
        ("east", "true"),
    ];
    let cap = st("minecraft:brown_mushroom_block", &all);
    let red = st("minecraft:red_mushroom_block", &all);
    with_p(&w, |p| {
        for (dir, face) in [
            (Direction::Down, "down"),
            (Direction::Up, "up"),
            (Direction::North, "north"),
            (Direction::South, "south"),
            (Direction::West, "west"),
            (Direction::East, "east"),
        ] {
            let want = with_prop(env5(), cap, face, "false").unwrap();
            let got = super::update::update_shape(p, cap, dir, AT.relative(dir), cap, AT).unwrap();
            assert_eq!(
                got,
                want,
                "brown cap next to a brown cap {dir:?}: want {}, got {}",
                name_of(want),
                name_of(got)
            );
            let got = super::update::update_shape(p, cap, dir, AT.relative(dir), red, AT).unwrap();
            assert_eq!(got, cap, "a red cap {dir:?} is another block: got {}", name_of(got));
        }
    });
}

#[test]
fn update_shape_support_classes_follow_vanilla_rules() {
    let env = env5();
    let air = env.air;
    // SnowLayerBlock: a snow layer needs a full collision top face; air is invalid.
    let snow = st("minecraft:snow", &[("layers", "1")]);
    let stone = st("minecraft:stone", &[]);
    let mut w = world();
    w.set_state(AT.below(), air).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, snow, Direction::Down, AT.below(), air, AT).unwrap(),
            air
        );
    });
    let mut w = world();
    w.set_state(AT.below(), stone).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, snow, Direction::Down, AT.below(), stone, AT).unwrap(),
            snow
        );
    });

    // SeagrassBlock: valid support remains and schedules the water fluid tick.
    let seagrass = st("minecraft:seagrass", &[]);
    let mut w = world();
    w.set_state(AT.below(), stone).unwrap();
    w.set_state(AT, seagrass).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, seagrass, Direction::Down, AT.below(), stone, AT).unwrap(),
            seagrass
        );
    });
    let text = crate::features::exec::diff::canonical_text(&w.encode_diff(0).unwrap().0).unwrap();
    assert!(text
        .lines()
        .any(|line| line.starts_with("T1 ") || line.starts_with("T0 ")));

    // PathBlock only schedules its block tick when the block above changes.
    let path = st("minecraft:dirt_path", &[]);
    let mut w = world();
    w.set_state(AT.above(), stone).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, path, Direction::Up, AT.above(), stone, AT).unwrap(),
            path
        );
    });
    let text = crate::features::exec::diff::canonical_text(&w.encode_diff(0).unwrap().0).unwrap();
    assert!(
        text.lines().any(|line| line.starts_with("T0 ")),
        "invalid path must schedule a block tick: {text}"
    );

    // FenceBlock recomputes the horizontal connection property and preserves every
    // Block.isExceptionForConnection exception from the 26.3 vanilla source.
    let fence = st("minecraft:oak_fence", &[("north", "false")]);
    let neighbour = st("minecraft:oak_fence", &[]);
    let mut w = world();
    w.set_state(AT.relative(Direction::North), neighbour).unwrap();
    with_p(&w, |p| {
        let got = super::update::update_shape(p, fence, Direction::North, AT.relative(Direction::North), neighbour, AT)
            .unwrap();
        assert_eq!(super::shared::prop(env, got, "north"), Some("true"));
    });
    for name in [
        "minecraft:oak_leaves",
        "minecraft:barrier",
        "minecraft:carved_pumpkin",
        "minecraft:jack_o_lantern",
        "minecraft:melon",
        "minecraft:pumpkin",
        "minecraft:black_shulker_box",
        "minecraft:blue_shulker_box",
        "minecraft:brown_shulker_box",
        "minecraft:cyan_shulker_box",
        "minecraft:gray_shulker_box",
        "minecraft:green_shulker_box",
        "minecraft:light_blue_shulker_box",
        "minecraft:light_gray_shulker_box",
        "minecraft:lime_shulker_box",
        "minecraft:magenta_shulker_box",
        "minecraft:orange_shulker_box",
        "minecraft:pink_shulker_box",
        "minecraft:purple_shulker_box",
        "minecraft:red_shulker_box",
        "minecraft:shulker_box",
        "minecraft:white_shulker_box",
        "minecraft:yellow_shulker_box",
    ] {
        let exception = st(name, &[]);
        let mut w = world();
        w.set_state(AT.relative(Direction::North), exception).unwrap();
        with_p(&w, |p| {
            let got =
                super::update::update_shape(p, fence, Direction::North, AT.relative(Direction::North), exception, AT)
                    .unwrap();
            assert_eq!(super::shared::prop(env, got, "north"), Some("false"), "{name}");
        });
    }

    for (self_name, neighbour_name, expected) in [
        ("minecraft:oak_fence", "minecraft:crimson_fence", "true"),
        ("minecraft:crimson_fence", "minecraft:warped_fence", "true"),
        ("minecraft:oak_fence", "minecraft:nether_brick_fence", "false"),
        ("minecraft:nether_brick_fence", "minecraft:nether_brick_fence", "true"),
    ] {
        let fence = st(self_name, &[("north", "false")]);
        let neighbour = st(neighbour_name, &[]);
        let mut w = world();
        w.set_state(AT.relative(Direction::North), neighbour).unwrap();
        with_p(&w, |p| {
            let got =
                super::update::update_shape(p, fence, Direction::North, AT.relative(Direction::North), neighbour, AT)
                    .unwrap();
            assert_eq!(
                super::shared::prop(env, got, "north"),
                Some(expected),
                "{self_name} -> {neighbour_name}"
            );
        });
    }

    for (gate_facing, expected) in [("east", "true"), ("north", "false")] {
        let gate = st("minecraft:oak_fence_gate", &[("facing", gate_facing)]);
        let mut w = world();
        w.set_state(AT.relative(Direction::North), gate).unwrap();
        with_p(&w, |p| {
            let got = super::update::update_shape(p, fence, Direction::North, AT.relative(Direction::North), gate, AT)
                .unwrap();
            assert_eq!(
                super::shared::prop(env, got, "north"),
                Some(expected),
                "gate facing {gate_facing}"
            );
        });
    }

    // StairBlock updates its shape on horizontal neighbour changes (straight is stable without a matching stair).
    let stair = st(
        "minecraft:oak_stairs",
        &[
            ("facing", "north"),
            ("half", "bottom"),
            ("shape", "straight"),
            ("waterlogged", "false"),
        ],
    );
    with_p(&w, |p| {
        let got =
            super::update::update_shape(p, stair, Direction::East, AT.relative(Direction::East), air, AT).unwrap();
        assert_eq!(super::shared::prop(env, got, "shape"), Some("straight"));
    });
    let corner = st(
        "minecraft:oak_stairs",
        &[
            ("facing", "east"),
            ("half", "bottom"),
            ("shape", "straight"),
            ("waterlogged", "false"),
        ],
    );
    let mut w = world();
    w.set_state(AT.relative(Direction::North), corner).unwrap();
    with_p(&w, |p| {
        let got =
            super::update::update_shape(p, stair, Direction::North, AT.relative(Direction::North), corner, AT).unwrap();
        assert_eq!(super::shared::prop(env, got, "shape"), Some("outer_right"));
    });

    // WallTorchBlock drops only when the supporting face opposite its facing is gone.
    let torch = st("minecraft:wall_torch", &[("facing", "north")]);
    let mut w = world();
    w.set_state(AT.relative(Direction::South), stone).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, torch, Direction::South, AT.relative(Direction::South), stone, AT).unwrap(),
            torch
        );
        assert_eq!(
            super::update::update_shape(p, torch, Direction::South, AT.relative(Direction::South), air, AT).unwrap(),
            air
        );
    });
}

#[test]
fn update_shape_double_plant_classes_keep_only_a_matching_pair() {
    let env = env5();
    let air = env.air;
    for name in ["minecraft:tall_grass", "minecraft:sunflower", "minecraft:tall_seagrass"] {
        let lower = st(name, &[("half", "lower")]);
        let upper = st(name, &[("half", "upper")]);
        let mut w = world();
        w.set_state(AT.below(), lower).unwrap();
        w.set_state(AT, upper).unwrap();
        with_p(&w, |p| {
            let got = super::update::update_shape(p, upper, Direction::Down, AT.below(), lower, AT).unwrap();
            assert_eq!(got, upper, "{name} upper half must survive with its lower half");
            let got = super::update::update_shape(p, upper, Direction::Down, AT.below(), air, AT).unwrap();
            assert_eq!(got, air, "{name} upper half must drop without its lower half");
        });
    }
}

#[test]
fn update_shape_sugar_cane_and_lily_pad_match_vanilla_survival() {
    let env = env5();
    let air = env.air;
    let cane = st("minecraft:sugar_cane", &[("age", "0")]);
    let mut w = world();
    w.set_state(AT.below(), air).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, cane, Direction::Down, AT.below(), air, AT).unwrap(),
            cane
        );
    });
    let text = crate::features::exec::diff::canonical_text(&w.encode_diff(0).unwrap().0).unwrap();
    assert!(
        text.lines().any(|line| line.starts_with("T0 ")),
        "invalid cane must schedule a block tick: {text}"
    );

    let pad = st("minecraft:lily_pad", &[]);
    let stone = st("minecraft:stone", &[]);
    let mut w = world();
    w.set_state(AT.below(), stone).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(p, pad, Direction::Down, AT.below(), stone, AT).unwrap(),
            air
        );
    });
}

// ------------------------------------------------------------------------------------------------ updateShapeAtEdge

/// `StructureTemplate.updateShapeAtEdge` passes the voxel's NEW state (`newState`) to the neighbour's `updateShape`.
/// A lone upper half of tall seagrass (`TallSeagrassBlock.getFluidState`: a water source) with stone below cannot
/// survive (`TallSeagrassBlock.canSurvive`: UPPER needs its LOWER half below), so the first face processed turns it into
/// air. Its neighbours are flowing water (`LiquidBlock.updateShape` schedules a fluid tick only if this state or the
/// neighbour state is a source): with the new state (air) no neighbour schedules a tick; with the old state (a source)
/// one would.
#[test]
fn shape_edge_update_hands_the_new_state_to_the_neighbour() {
    use crate::features::exec::diff::canonical_text;
    let mut w = world();
    let env = env5();
    let seagrass = st("minecraft:tall_seagrass", &[("half", "upper")]);
    let flowing = st("minecraft:water", &[("level", "1")]);
    assert_ne!(
        env.state(seagrass).unwrap().fluid,
        0,
        "tall seagrass carries a water source"
    );
    assert_ne!(
        env.state(flowing).unwrap().fluid,
        env.state(seagrass).unwrap().fluid,
        "water level 1 is flowing water"
    );
    w.set_state(AT, seagrass).unwrap();
    for dir in [
        Direction::Up,
        Direction::North,
        Direction::South,
        Direction::West,
        Direction::East,
    ] {
        w.set_state(AT.relative(dir), flowing).unwrap();
    }
    w.set_state(AT.below(), st("minecraft:stone", &[])).unwrap();
    let mut shape = super::shape::Shape::new(&[AT.x, AT.y, AT.z, AT.x, AT.y, AT.z]).unwrap();
    shape.fill(AT);
    with_p(&w, |p| super::shape::update_shape_at_edge(p, &shape)).unwrap();
    use crate::features::exec::world::WorldView;
    let now = w.state_id(AT).unwrap();
    assert_eq!(now, env.air, "the lone upper half becomes air, got {}", name_of(now));
    let text = canonical_text(&w.encode_diff(0).unwrap().0).unwrap();
    let ticks: Vec<&str> = text.lines().filter(|l| l.starts_with('T')).collect();
    assert!(
        ticks.is_empty(),
        "no neighbour sees a fluid source after the seagrass turned into air, but ticks were scheduled: {ticks:?}"
    );
}

// ------------------------------------------------------------------------------------------------ TreeFeature bounds

/// `minecraft:oak` with a fixed tree height (straight trunk 5 + 0 + 0).
fn oak_of_height(height: i32) -> Implemented {
    let mut v = configured("minecraft:oak");
    let Value::Map(fields) = &mut v else {
        panic!("oak config")
    };
    let (_, trunk) = fields.iter_mut().find(|(k, _)| k == "trunk_placer").unwrap();
    let Value::Map(trunk) = trunk else {
        panic!("trunk placer")
    };
    for (k, x) in trunk.iter_mut() {
        match k.as_str() {
            "base_height" => *x = Value::I32(height),
            "height_rand_a" | "height_rand_b" => *x = Value::I32(0),
            _ => {}
        }
    }
    compile(&v)
}

/// `TreeFeature.doPlace`: `maxY = max(origin.y, trunkOrigin.y) + treeHeight + 1` must be `<= level.getMaxY() + 1`
/// (319 + 1 in the overworld), otherwise the feature returns false before touching the level.
#[test]
fn tree_top_bound_rejects_a_tree_one_block_too_high() {
    use crate::features::exec::world::WorldView;
    let env = env5();
    let tree = oak_of_height(5);
    let w = world();
    assert_eq!(w.min_y() + w.height() - 1, 319);
    // origin.y + 5 + 1 = 321 > 320: rejected
    let origin = BlockPos::new(8, 315, 8);
    let ctx = FeatureCtx::new(env, &w, None);
    let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 7);
    let got = tree.place(&ctx, &mut rng, origin);
    assert!(
        matches!(got, Ok(false)),
        "a 5-high tree at y=315 exceeds the build top (maxY 321 > 320): want Ok(false), got {got:?}"
    );
    let text = crate::features::exec::diff::canonical_text(&w.encode_diff(0).unwrap().0).unwrap();
    let writes: Vec<&str> = text.lines().filter(|l| l.starts_with("P ")).collect();
    assert!(writes.is_empty(), "a rejected tree writes nothing: {writes:?}");
    // one block lower (maxY 320) the bound holds and the tree is placed
    let w = world();
    let ctx = FeatureCtx::new(env, &w, None);
    let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 7);
    let got = tree.place(&ctx, &mut rng, BlockPos::new(8, 314, 8));
    assert!(
        matches!(got, Ok(true)),
        "a 5-high tree at y=314 fits (maxY 320): got {got:?}"
    );
}

#[test]
fn tree_accepts_foliage_when_the_trunk_set_is_empty() {
    let mut w = world();
    let stone = st("minecraft:stone", &[]);
    w.set_state(AT.below(), stone).unwrap();
    with_p(&w, |p| {
        p.sets.foliage.insert(AT);
        assert!(
            !p.placement_failed_for_test(true),
            "a successful tree with foliage writes must not be rejected when the trunk set is empty"
        );
    });
}

#[test]
fn tree_free_height_stops_two_blocks_before_the_first_obstruction() {
    let mut w = world();
    let stone = st("minecraft:stone", &[]);
    w.set_state(AT.offset(0, 2, 0), stone).unwrap();
    with_p(&w, |p| {
        assert_eq!(
            p.max_free_tree_height_for_test(5, AT).unwrap(),
            0,
            "the first blocked layer at y=2 returns y-2, matching TreeFeature.getMaxFreeTreeHeight"
        );
    });
}

// ------------------------------------------------------------------------------------------------ FallenTreeFeature

/// `FallenTreeFeature.setGroundHeightForFallenLogStartPos`: from `start.above()` it tests `mayPlaceOn` (valid tree
/// position over a sturdy top face) 6 times, moving down after every miss, so with no ground in reach the start ends 6
/// below `start.above()`, i.e. at `origin.y - 5`. Here every column is air down to a stone floor at `origin.y - 6`, so the
/// log (`canPlaceEntireFallenLog`: every block over solid ground) lies on the floor at `origin.y - 5`.
#[test]
fn fallen_log_start_searches_six_blocks_down() {
    use crate::features::exec::world::WorldView;
    let env = env5();
    let fallen = compile(&configured("minecraft:fallen_oak_tree"));
    let log = env.block_index("minecraft:oak_log").unwrap();
    let origin = BlockPos::new(8, 200, 8);
    let stone = st("minecraft:stone", &[]);
    for seed in 0..16 {
        let mut w = world();
        for x in 0..16 {
            for z in 0..16 {
                for y in origin.y - 6..=origin.y + 12 {
                    let s = if y == origin.y - 6 { stone } else { env.air };
                    w.set_state(BlockPos::new(x, y, z), s).unwrap();
                }
            }
        }
        let ctx = FeatureCtx::new(env, &w, None);
        let mut rng = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        assert!(matches!(fallen.place(&ctx, &mut rng, origin), Ok(true)));
        let mut by_y = std::collections::BTreeMap::<i32, usize>::new();
        for x in 0..16 {
            for z in 0..16 {
                for y in origin.y - 6..=origin.y + 12 {
                    let s = w.state_id(BlockPos::new(x, y, z)).unwrap();
                    if env.state(s).unwrap().block == log {
                        *by_y.entry(y).or_default() += 1;
                    }
                }
            }
        }
        // the stump at the origin, the fallen log (length uniform(4, 7) - 2) on the floor, nothing in between
        assert_eq!(
            by_y.get(&origin.y),
            Some(&1),
            "seed {seed}: stump at the origin, logs by y {by_y:?}"
        );
        let on_floor = by_y.get(&(origin.y - 5)).copied().unwrap_or(0);
        assert!(
            (2..=5).contains(&on_floor) && by_y.len() == 2,
            "seed {seed}: the log must lie on the floor at y={} (2..=5 blocks) and nowhere else; logs by y {by_y:?}",
            origin.y - 5
        );
    }
}

// ------------------------------------------------------------------------------------------------ TreeFeature.updateLeaves

/// `TreeFeature.updateLeaves`: a neighbour is queued only if `!shape.isFull(neighbour)`, so every voxel is filled once
/// and the loop ends. The first 400 `RUN` lines of the JVM synthetic tree fixture (`FeaturesSynthTrees263`: result, draw
/// count and canonical diff hash of vanilla) are replayed on a worker thread with a deadline: they must finish and
/// match the JVM. Revisiting full voxels re-queues a log and its leaves forever (a log has distance 0, so its leaf
/// neighbours go back to layer 1 and the leaves put the log back into layer 0).
#[test]
fn update_leaves_terminates_and_matches_the_jvm() {
    use std::sync::mpsc;
    use std::time::Duration;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp5/synth-trees.txt");
    let text = std::fs::read_to_string(path).unwrap();
    let mut runs = 0;
    let subset: String = text
        .lines()
        .filter(|l| {
            if l.starts_with("RUN ") {
                runs += 1;
            }
            !l.starts_with("RUN ") || runs <= 400
        })
        .map(|l| format!("{l}\n"))
        .collect();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(super::tests::replay_synth(&subset));
    });
    let Ok(stats) = rx.recv_timeout(Duration::from_secs(5)) else {
        panic!("updateLeaves did not finish 400 JVM tree runs within 5 s: vanilla fills every voxel once and stops");
    };
    assert!(
        stats.mismatches.is_empty(),
        "{} of {} compared runs differ from the JVM, first: {:?}",
        stats.mismatches.len(),
        stats.compared,
        stats.mismatches.first()
    );
    assert!(stats.placed > 50, "{stats:?}");
}

/// `AbstractBedBlock.updateShape`: only the partner-facing neighbour is checked; a valid opposite half copies OCCUPIED.
#[test]
fn straw_bed_checks_its_partner_and_copies_occupied() {
    let env = env5();
    let foot = st(
        "minecraft:straw_bed",
        &[("part", "foot"), ("facing", "east"), ("occupied", "false")],
    );
    let occupied_head = st(
        "minecraft:straw_bed",
        &[("part", "head"), ("facing", "east"), ("occupied", "true")],
    );
    let air = env.air;
    let w = world();
    with_p(&w, |p| {
        let got = super::update::update_shape(
            p,
            foot,
            Direction::East,
            AT.relative(Direction::East),
            occupied_head,
            AT,
        )
        .unwrap();
        assert_eq!(
            super::shared::prop(env, got, "occupied"),
            Some("true"),
            "the foot copies OCCUPIED from its matching head"
        );
        assert_eq!(
            super::update::update_shape(p, foot, Direction::North, AT.relative(Direction::North), air, AT).unwrap(),
            foot,
            "a non-partner direction does not validate or remove the bed"
        );
        assert_eq!(
            super::update::update_shape(p, foot, Direction::East, AT.relative(Direction::East), air, AT).unwrap(),
            air,
            "the missing partner removes the foot"
        );
    });
}

/// `CreakingHeartBlock.updateShape`: every neighbour update schedules a block tick and preserves the state.
#[test]
fn creaking_heart_schedules_a_block_tick_on_neighbour_update() {
    let heart = st("minecraft:creaking_heart", &[]);
    let w = world();
    with_p(&w, |p| {
        assert_eq!(
            super::update::update_shape(
                p,
                heart,
                Direction::North,
                AT.relative(Direction::North),
                env5().air,
                AT
            )
            .unwrap(),
            heart
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&w.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T0 ")),
        "missing Creaking Heart block tick: {diff}"
    );
}

/// `FlowerBlock.updateShape` is inherited by `EyeblossomBlock`: unsupported vegetation becomes air.
#[test]
fn eyeblossom_uses_vegetation_support() {
    let env = env5();
    let flower = st("minecraft:closed_eyeblossom", &[]);
    let dirt = st("minecraft:dirt", &[]);
    let air = env.air;
    let mut supported = world();
    supported.set_state(AT.below(), dirt).unwrap();
    with_p(&supported, |p| {
        assert_eq!(
            super::update::update_shape(p, flower, Direction::North, AT.relative(Direction::North), air, AT).unwrap(),
            flower
        );
    });

    let mut unsupported = world();
    unsupported.set_state(AT.below(), air).unwrap();
    with_p(&unsupported, |p| {
        assert_eq!(
            super::update::update_shape(p, flower, Direction::North, AT.relative(Direction::North), air, AT).unwrap(),
            air,
            "FlowerBlock.canSurvive fails without #supports_vegetation below"
        );
    });
    unsupported.set_state(AT.below(), dirt).unwrap();
    with_p(&unsupported, |p| {
        assert_eq!(
            super::update::update_shape(p, flower, Direction::North, AT.relative(Direction::North), air, AT).unwrap(),
            flower,
            "dirt belongs to #supports_vegetation"
        );
    });
}

/// `SlabBlock.updateShape`: waterlogged slabs schedule a water tick for any neighbour direction.
#[test]
fn waterlogged_slab_schedules_a_fluid_tick() {
    let wet_slab = st("minecraft:oak_slab", &[("type", "bottom"), ("waterlogged", "true")]);
    let dry_slab = st("minecraft:oak_slab", &[("type", "bottom"), ("waterlogged", "false")]);
    let air = env5().air;
    let wet = world();
    with_p(&wet, |p| {
        assert_eq!(
            super::update::update_shape(p, wet_slab, Direction::Up, AT.above(), air, AT).unwrap(),
            wet_slab
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&wet.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T1 ")),
        "missing slab water tick: {diff}"
    );

    let dry = world();
    with_p(&dry, |p| {
        assert_eq!(
            super::update::update_shape(p, dry_slab, Direction::Up, AT.above(), air, AT).unwrap(),
            dry_slab
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&dry.encode_diff(0).unwrap().0).unwrap();
    assert!(
        !diff.lines().any(|line| line.starts_with("T1 ")),
        "dry slab scheduled water: {diff}"
    );
}

/// `IronBarsBlock.updateShape`: horizontal states follow sturdy neighbours and every waterlogged update schedules water.
#[test]
fn iron_bars_update_connections_and_water_ticks() {
    let bars = st("minecraft:iron_bars", &[("waterlogged", "false")]);
    let wet_bars = st("minecraft:iron_bars", &[("waterlogged", "true")]);
    let stone = st("minecraft:stone", &[]);
    let leaf = st(
        "minecraft:oak_leaves",
        &[("distance", "1"), ("persistent", "true"), ("waterlogged", "false")],
    );
    let env = env5();
    let w = world();
    with_p(&w, |p| {
        let connected =
            super::update::update_shape(p, bars, Direction::North, AT.relative(Direction::North), stone, AT).unwrap();
        assert_eq!(super::shared::prop(env, connected, "north"), Some("true"));
        let excepted =
            super::update::update_shape(p, bars, Direction::North, AT.relative(Direction::North), leaf, AT).unwrap();
        assert_eq!(super::shared::prop(env, excepted, "north"), Some("false"));
    });

    let wet = world();
    with_p(&wet, |p| {
        let connected =
            super::update::update_shape(p, wet_bars, Direction::East, AT.relative(Direction::East), stone, AT).unwrap();
        assert_eq!(super::shared::prop(env, connected, "east"), Some("true"));
    });
    let diff = crate::features::exec::diff::canonical_text(&wet.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T1 ")),
        "missing iron-bars water tick: {diff}"
    );
}

/// `StainedGlassPaneBlock` inherits `IronBarsBlock.updateShape` and `attachsTo` in 26.3.
#[test]
fn stained_glass_pane_update_matches_iron_bars_attachment_rules() {
    let env = env5();
    let pane = st("minecraft:white_stained_glass_pane", &[("waterlogged", "false")]);
    let wet_pane = st("minecraft:white_stained_glass_pane", &[("waterlogged", "true")]);
    let other_pane = st("minecraft:orange_stained_glass_pane", &[("waterlogged", "false")]);
    let bars = st("minecraft:iron_bars", &[("waterlogged", "false")]);
    let wall = st(
        "minecraft:cobblestone_wall",
        &[
            ("north", "none"),
            ("east", "none"),
            ("south", "none"),
            ("west", "none"),
            ("up", "true"),
            ("waterlogged", "false"),
        ],
    );
    let stone = st("minecraft:stone", &[]);
    let leaves = st(
        "minecraft:oak_leaves",
        &[("distance", "1"), ("persistent", "true"), ("waterlogged", "false")],
    );
    let empty = world();
    with_p(&empty, |p| {
        for (neighbour, expected) in [
            (stone, true),
            (bars, true),
            (other_pane, true),
            (wall, true),
            (leaves, false),
        ] {
            let updated =
                super::update::update_shape(p, pane, Direction::East, AT.relative(Direction::East), neighbour, AT)
                    .unwrap();
            assert_eq!(
                super::shared::prop(env, updated, "east"),
                Some(if expected { "true" } else { "false" }),
                "neighbor {}",
                name_of(neighbour)
            );
        }

        let updated =
            super::update::update_shape(p, wall, Direction::North, AT.relative(Direction::North), pane, AT).unwrap();
        assert_eq!(super::shared::prop(env, updated, "north"), Some("low"));
    });

    let wet = world();
    with_p(&wet, |p| {
        super::update::update_shape(p, wet_pane, Direction::Up, AT.above(), env.air, AT).unwrap();
    });
    let diff = crate::features::exec::diff::canonical_text(&wet.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T1 ")),
        "missing pane water tick: {diff}"
    );
}

/// `WallBlock.updateShape`: neighbour connections set LOW/TALL sides, recompute UP, and preserve water ticks.
#[test]
fn wall_updates_side_shape_post_and_water_tick() {
    let env = env5();
    let wall = st(
        "minecraft:cobblestone_wall",
        &[
            ("north", "none"),
            ("east", "none"),
            ("south", "none"),
            ("west", "none"),
            ("up", "false"),
            ("waterlogged", "false"),
        ],
    );
    let stone = st("minecraft:stone", &[]);
    let air = env.air;
    let mut covered = world();
    covered.set_state(AT.above(), stone).unwrap();
    with_p(&covered, |p| {
        let got =
            super::update::update_shape(p, wall, Direction::North, AT.relative(Direction::North), stone, AT).unwrap();
        assert_eq!(super::shared::prop(env, got, "north"), Some("tall"));
        assert_eq!(super::shared::prop(env, got, "up"), Some("true"));
    });

    let raised = super::shared::with_prop(env, wall, "up", "false").unwrap();
    let empty = world();
    with_p(&empty, |p| {
        let got = super::update::update_shape(p, raised, Direction::Up, AT.above(), air, AT).unwrap();
        assert_eq!(
            super::shared::prop(env, got, "up"),
            Some("true"),
            "an isolated wall keeps its post"
        );
    });

    let north_side = super::shared::with_prop(env, wall, "north", "low").unwrap();
    with_p(&empty, |p| {
        let got = super::update::update_shape(p, north_side, Direction::Up, AT.above(), air, AT).unwrap();
        assert_eq!(
            super::shared::prop(env, got, "up"),
            Some("true"),
            "a north-only wall side raises the post because the north/south pair differs"
        );
    });

    let wet_wall = super::shared::with_prop(env, wall, "waterlogged", "true").unwrap();
    let wet = world();
    with_p(&wet, |p| {
        assert_eq!(
            super::update::update_shape(p, wet_wall, Direction::Down, AT.below(), air, AT).unwrap(),
            wet_wall
        );
    });
    let diff = crate::features::exec::diff::canonical_text(&wet.encode_diff(0).unwrap().0).unwrap();
    assert!(
        diff.lines().any(|line| line.starts_with("T1 ")),
        "missing wall water tick: {diff}"
    );
}

/// The audit found low wall sides under leaf canopies: leaves have a full collision shape but no sturdy face.
#[test]
fn wall_uses_bottom_collision_not_sturdiness_under_leaves() {
    let env = env5();
    let corner = st(
        "minecraft:cobblestone_wall",
        &[
            ("north", "none"),
            ("east", "low"),
            ("south", "low"),
            ("west", "none"),
            ("up", "true"),
        ],
    );
    let tall_corner = with_prop(env, with_prop(env, corner, "east", "tall").unwrap(), "south", "tall").unwrap();
    let stone = st("minecraft:cobblestone", &[]);
    for (above, expected) in [
        (env.air, corner),
        (st("minecraft:dark_oak_leaves", &[("distance", "4")]), tall_corner),
        (st("minecraft:oak_leaves", &[("distance", "3")]), tall_corner),
        (st("minecraft:pale_oak_leaves", &[("distance", "6")]), tall_corner),
    ] {
        let mut covered = world();
        covered.set_state(AT.above(), above).unwrap();
        with_p(&covered, |p| {
            for (dir, nstate) in [(Direction::Up, above), (Direction::East, stone)] {
                let got = super::update::update_shape(p, corner, dir, AT.relative(dir), nstate, AT).unwrap();
                assert_eq!(got, expected, "{dir:?} under {}: {}", name_of(above), name_of(got));
            }
        });
    }
}

fn north_south_wall() -> StateId {
    st(
        "minecraft:cobblestone_wall",
        &[
            ("north", "low"),
            ("east", "none"),
            ("south", "low"),
            ("west", "none"),
            ("up", "false"),
            ("waterlogged", "false"),
        ],
    )
}

/// One snow layer has an empty collision underside despite its full support face.
#[test]
fn wall_uses_exact_collision_for_snow_and_slab_caps() {
    let env = env5();
    let wall = north_south_wall();
    let tall = with_prop(env, with_prop(env, wall, "north", "tall").unwrap(), "south", "tall").unwrap();
    let stone = st("minecraft:stone", &[]);
    for (above, expected) in [
        (env.air, wall),
        (st("minecraft:water", &[("level", "0")]), wall),
        (stone, tall),
        (st("minecraft:snow", &[("layers", "1")]), wall),
        (st("minecraft:snow", &[("layers", "2")]), tall),
        (st("minecraft:snow", &[("layers", "8")]), tall),
        (st("minecraft:stone_slab", &[("type", "top")]), wall),
        (st("minecraft:stone_slab", &[("type", "bottom")]), tall),
        (st("minecraft:stone_slab", &[("type", "double")]), tall),
        (st("minecraft:torch", &[]), wall), // The WP5 fixture lacks the post-override tag.
    ] {
        let mut covered = world();
        covered.set_state(AT.above(), above).unwrap();
        with_p(&covered, |p| {
            for (dir, nstate) in [(Direction::Up, above), (Direction::North, stone)] {
                let got = super::update::update_shape(p, wall, dir, AT.relative(dir), nstate, AT).unwrap();
                assert_eq!(got, expected, "{dir:?} under {}: {}", name_of(above), name_of(got));
            }
        });
    }
}

#[test]
fn wall_declines_unproven_caps_instead_of_guessing() {
    use crate::features::exec::ExecError;

    let wall = north_south_wall();
    let stone = st("minecraft:stone", &[]);
    let shulker = st("minecraft:shulker_box", &[("facing", "up")]);
    // A live shulker can extend, even though the baked shape (without its block entity) is a full cube.
    assert_ne!(
        env5().state(shulker).unwrap().flags & crate::features::blocks::state_flags::FULL_COLLISION_BLOCK,
        0
    );
    for (block, above) in [
        ("minecraft:oak_fence", st("minecraft:oak_fence", &[])),
        (
            "minecraft:oak_fence",
            st("minecraft:oak_fence", &[("north", "true"), ("south", "true")]),
        ),
        ("minecraft:glass_pane", st("minecraft:glass_pane", &[])),
        ("minecraft:shulker_box", shulker),
    ] {
        let mut covered = world();
        covered.set_state(AT.above(), above).unwrap();
        let err = ExecError::Unsupported(format!("WALL_CAP_UNPROVEN: {block} (state {above})"));
        with_p(&covered, |p| {
            for (dir, nstate) in [(Direction::Up, above), (Direction::North, stone)] {
                let got = super::update::update_shape(p, wall, dir, AT.relative(dir), nstate, AT);
                assert_eq!(got, Err(err.clone()), "{dir:?} under {}", name_of(above));
            }
            let got = super::update::update_shape(p, wall, Direction::Down, AT.below(), stone, AT);
            assert_eq!(got, Ok(wall), "a downward update never reads the cap");
        });
    }
}

#[test]
fn wall_cap_decline_propagates_through_shape_edge_update() {
    use crate::features::exec::ExecError;

    let mut w = world();
    let wall_pos = AT.relative(Direction::North);
    let cap = st("minecraft:oak_fence", &[]);
    w.set_state(AT, st("minecraft:stone", &[])).unwrap();
    w.set_state(wall_pos, north_south_wall()).unwrap();
    w.set_state(wall_pos.above(), cap).unwrap();
    let mut shape = super::shape::Shape::new(&[AT.x, AT.y, AT.z, AT.x, AT.y, AT.z]).unwrap();
    shape.fill(AT);
    let result = with_p(&w, |p| super::shape::update_shape_at_edge(p, &shape));
    assert_eq!(
        result,
        Err(ExecError::Unsupported(format!(
            "WALL_CAP_UNPROVEN: minecraft:oak_fence (state {cap})"
        )))
    );
}

/// Region 09 had an east/south corner directly below a matching cobblestone wall.
#[test]
fn stacked_wall_updates_each_side_from_the_matching_upper_arm() {
    let lower = st(
        "minecraft:cobblestone_wall",
        &[
            ("north", "none"),
            ("east", "low"),
            ("south", "low"),
            ("west", "none"),
            ("up", "true"),
            ("waterlogged", "false"),
        ],
    );
    let corner = with_prop(
        env5(),
        with_prop(env5(), lower, "east", "tall").unwrap(),
        "south",
        "tall",
    )
    .unwrap();
    let east_only = with_prop(env5(), lower, "south", "none").unwrap();
    let east_tall = with_prop(env5(), lower, "east", "tall").unwrap();
    let post_only = with_prop(env5(), east_only, "east", "none").unwrap();
    let west_only = with_prop(env5(), post_only, "west", "tall").unwrap();
    let stone = st("minecraft:cobblestone", &[]);
    for (above, expected) in [
        (corner, corner),
        (east_only, east_tall),
        (post_only, lower),
        (west_only, lower),
    ] {
        let mut covered = world();
        covered.set_state(AT.above(), above).unwrap();
        with_p(&covered, |p| {
            for (dir, nstate) in [(Direction::Up, above), (Direction::East, stone)] {
                let got = super::update::update_shape(p, lower, dir, AT.relative(dir), nstate, AT).unwrap();
                assert_eq!(got, expected, "{dir:?} under {}: {}", name_of(above), name_of(got));
            }
        });
    }
}

/// An upper arm covers the center test shape even if the upper post is absent.
#[test]
fn stacked_wall_raises_post_under_an_upper_arm_when_its_sides_stay_low() {
    let lower = north_south_wall();
    let raised = with_prop(env5(), lower, "up", "true").unwrap();
    let north_only = with_prop(env5(), lower, "south", "none").unwrap();
    let empty = with_prop(env5(), north_only, "north", "none").unwrap();
    let east_only = with_prop(env5(), empty, "east", "low").unwrap();
    let south_tall = with_prop(env5(), with_prop(env5(), lower, "up", "true").unwrap(), "south", "tall").unwrap();
    let south_only = with_prop(env5(), empty, "south", "low").unwrap();
    let both_tall = with_prop(
        env5(),
        with_prop(env5(), lower, "north", "tall").unwrap(),
        "south",
        "tall",
    )
    .unwrap();
    for (above, expected) in [
        (empty, lower),
        (east_only, raised),
        (south_only, south_tall),
        (lower, both_tall),
    ] {
        with_p(&world(), |p| {
            let got = super::update::update_shape(p, lower, Direction::Up, AT.above(), above, AT).unwrap();
            assert_eq!(got, expected, "under {}: {}", name_of(above), name_of(got));
        });
    }
}

/// `ChestBlock.updateShape`: only accept paths that leave the chest and its block entity untouched.
#[test]
fn chest_shape_updates_preserve_block_entities_and_schedule_water() {
    use crate::features::dir::Direction::{East, Up, West};
    use crate::features::exec::spring::FLUID_ID_WATER;
    use crate::features::exec::world::{Tick, PRIORITY_NORMAL};
    use crate::features::exec::ExecError;

    let chest = |name, facing, kind, waterlogged| {
        st(
            name,
            &[("facing", facing), ("type", kind), ("waterlogged", waterlogged)],
        )
    };
    let single = chest("minecraft:chest", "north", "single", "false");
    let left = chest("minecraft:chest", "north", "left", "false");
    let right = chest("minecraft:chest", "north", "right", "false");
    let south_right = chest("minecraft:chest", "south", "right", "false");
    let trapped_right = chest("minecraft:trapped_chest", "north", "right", "false");
    let wet = chest("minecraft:chest", "north", "single", "true");
    let stone = st("minecraft:cobblestone", &[]);

    for (state, dir, neighbour, changes_type) in [
        (single, East, stone, false),
        (single, East, single, false),
        (single, East, trapped_right, false),
        (single, East, south_right, false),
        (single, West, right, false),
        (single, East, right, true),
        (single, West, left, true),
        (left, East, single, false), // a horizontal neighbour of the same block never splits a half
        (left, East, trapped_right, true),
        (left, West, stone, false),
        (right, West, stone, true),
        (wet, East, stone, false),
        (wet, Up, right, false),
        (wet, East, right, true),
    ] {
        let w = world();
        let got = with_p(&w, |p| {
            super::update::update_shape(p, state, dir, AT.relative(dir), neighbour, AT)
        });
        if changes_type {
            assert!(
                matches!(&got, Err(ExecError::Unsupported(reason)) if reason.contains("block entity write")),
                "{} {dir:?} of {}: {got:?}",
                name_of(neighbour),
                name_of(state)
            );
        } else {
            assert_eq!(
                got.unwrap(),
                state,
                "{} {dir:?} of {}",
                name_of(neighbour),
                name_of(state)
            );
        }
        let core = w.core();
        assert!(core.be_ops.iter().all(Vec::is_empty));
        if state == wet {
            assert_eq!(
                core.new_fluid_ticks[4],
                [Tick {
                    id: FLUID_ID_WATER,
                    pos: AT,
                    priority: PRIORITY_NORMAL,
                }]
            );
        } else {
            assert!(core.new_fluid_ticks.iter().all(Vec::is_empty));
        }
    }
}
