//! Replay of the real 26.3 `BlockState.updateShape` fixture. The JVM calls both inherited multiface implementations
//! for every face mask, waterlogged value, direction and neighbour; its random proxy rejects every random draw.

use super::place::{Sets, TreeCfg, P};
use super::shared::Lvl;
use super::testing::env5;
use crate::features::dir::Direction;
use crate::features::exec::env::StateId;
use crate::features::exec::feature::{FeatureCtx, FeatureSlot, Implemented};
use crate::features::exec::testing_wp4::ScriptedRandom;
use crate::features::exec::trees::Wp5Feature;
use crate::features::exec::world::SnapshotWorld;
use crate::features::pos::BlockPos;

fn oak() -> TreeCfg {
    let env = env5();
    let value = &env
        .ir
        .programs
        .nodes
        .iter()
        .find(|n| n.kind != crate::features::program::ProgramKind::Placed && n.name.as_deref() == Some("minecraft:oak"))
        .expect("oak configured feature")
        .value;
    match FeatureSlot::compile(env, value) {
        FeatureSlot::Implemented(Implemented::Wp5(Wp5Feature::Tree(t))) => *t,
        other => panic!("oak compiled to {other:?}"),
    }
}

#[test]
fn jvm_multiface_update_shape_all_states_neighbours_and_ticks() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp6s/multiface-shape.tsv");
    let fixture = std::fs::read_to_string(path).expect("real JVM multiface shape fixture");
    let env = env5();
    let world = SnapshotWorld::filled(env, (0, 0), (-64, 384, 63), env.air, 0, 12345).unwrap();
    let cfg = oak();
    let ctx = FeatureCtx::new(env, &world, None);
    let mut rng = ScriptedRandom::new(&[]);
    let mut p = P {
        lv: Lvl { f: &ctx, sh: &cfg.sh },
        rng: &mut rng,
        cfg: &cfg,
        sets: Sets::default(),
    };
    let mut count = 0;
    let mut expected_water_ticks = 0;
    for line in fixture.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let row: Vec<usize> = line.split('\t').map(|v| v.parse().unwrap()).collect();
        assert_eq!(row.len(), 5, "{line}");
        // Each invocation has a distinct position so the world tick scheduler cannot coalesce fixture rows.
        let pos = BlockPos::new(8 + count % 8, -64 + count / 64, 8 + (count / 8) % 8);
        let dir = Direction::ALL[row[1]];
        let got = super::update::update_shape(
            &mut p,
            StateId::try_from(row[0]).unwrap(),
            dir,
            pos.relative(dir),
            StateId::try_from(row[2]).unwrap(),
            pos,
        )
        .unwrap_or_else(|e| panic!("JVM row {line}: {e}"));
        assert_eq!(usize::from(got), row[3], "JVM row {line}");
        expected_water_ticks += row[4];
        count += 1;
    }
    assert_eq!(count, 2 * 64 * 2 * 6 * 5);
    assert_eq!(rng.draws, 0, "MultifaceBlock.updateShape consumes no randomness");
    let (_, stats) = world.encode_diff(0).unwrap();
    assert_eq!(stats.fluid_ticks, expected_water_ticks);
    assert_eq!(stats.block_ticks, 0);
    assert_eq!(stats.voxels, 0, "updateShape returns a state without writing the world");
}
