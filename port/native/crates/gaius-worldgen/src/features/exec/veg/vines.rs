//! `VinesFeature`: a single vine at an empty position, attached to the first side face (in `Direction.values()`
//! order, never DOWN) whose neighbour can carry it. No random draws.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.VinesFeature
// mirror-of: net.minecraft.world.level.block.VineBlock

use super::common::{can_attach_face, has_attach_bits, info_at, is_empty_block, with_prop};
use super::Compiled;
use crate::features::dir::Direction;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Debug)]
pub struct Vines {
    /// `Blocks.VINE.defaultBlockState().setValue(getPropertyForFace(dir), true)` per direction (`None` for DOWN).
    states: [Option<StateId>; 6],
}

fn face_property(dir: Direction) -> Option<&'static str> {
    match dir {
        Direction::Down => None,
        Direction::Up => Some("up"),
        Direction::North => Some("north"),
        Direction::South => Some("south"),
        Direction::West => Some("west"),
        Direction::East => Some("east"),
    }
}

pub fn compile(env: &ExecEnv, _ty: &str, _c: &Cfg<'_>) -> Res<Compiled<Vines>> {
    if !has_attach_bits(env) {
        return Ok(Err("vines (the image lacks the canAttachTo bits)".into()));
    }
    let vine = env.default_state(env.block_index("minecraft:vine")?)?;
    let mut states = [None; 6];
    for dir in Direction::ALL {
        if let Some(name) = face_property(dir) {
            states[dir as usize] = Some(
                with_prop(env, vine, name, "true")
                    .ok_or_else(|| ExecError::Config(format!("vine has no property {name}")))?,
            );
        }
    }
    Ok(Ok(Vines { states }))
}

impl Vines {
    pub fn type_name(&self) -> &'static str {
        "vines"
    }

    /// `VineBlock.isAcceptableNeighbour(level, pos, dir)` = `MultifaceBlock.canAttachTo(level, dir, pos, state)`.
    fn acceptable_neighbour(&self, ctx: &FeatureCtx<'_>, pos: BlockPos, dir: Direction) -> Res<bool> {
        let face = if mutant("vines-attach-face-not-opposite") {
            dir
        } else {
            dir.opposite()
        };
        Ok(can_attach_face(info_at(ctx, pos)?, face))
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, pos: BlockPos) -> Res<bool> {
        if !is_empty_block(ctx, pos)? {
            return Ok(false);
        }
        for &dir in Direction::values() {
            if dir == Direction::Down && !mutant("vines-includes-down") {
                continue;
            }
            if self.acceptable_neighbour(ctx, pos.relative(dir), dir)? {
                let state = self.states[dir as usize].or(self.states[Direction::Up as usize]);
                let state = state.ok_or_else(|| ExecError::Config("vine state".into()))?;
                ctx.set_block(&*rng, pos, state, 2)?;
                if mutant("vines-keeps-looking") {
                    continue;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::cfg::cfg;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::value::Value;

    fn vines(e: &ExecEnv) -> Vines {
        let v = Value::Map(Vec::new());
        match compile(e, "vines", &cfg(&v, "vines").unwrap()).unwrap() {
            Ok(f) => f,
            Err(m) => panic!("{m}"),
        }
    }

    fn vine_faces(e: &ExecEnv, state: StateId) -> Vec<&'static str> {
        ["up", "north", "east", "south", "west"]
            .into_iter()
            .filter(|f| super::super::common::prop(e, state, f) == Some("true"))
            .collect()
    }

    #[test]
    fn vines_attach_to_the_first_side_in_direction_values_order_and_never_to_the_floor() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        let stone = state_of(e, "minecraft:stone");
        // stone to the east and to the north of (4, 70, 4), and below it
        for p in [
            BlockPos::new(5, 70, 4),
            BlockPos::new(4, 70, 3),
            BlockPos::new(4, 69, 4),
        ] {
            w.set_state(p, stone).unwrap();
        }
        let f = vines(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(4, 70, 4)).unwrap());
        assert_eq!(rng.draws, 0, "the feature draws nothing");
        let writes = region_writes(&w);
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].0, BlockPos::new(4, 70, 4));
        assert_eq!(writes[0].2, 2);
        assert_eq!(vine_faces(e, writes[0].1), vec!["north"], "NORTH comes before EAST");
        assert_eq!(at(&w, 4, 70, 4), writes[0].1);
    }

    #[test]
    fn vines_prefer_up_and_ignore_a_floor_only_support() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        let stone = state_of(e, "minecraft:stone");
        w.set_state(BlockPos::new(4, 71, 4), stone).unwrap();
        w.set_state(BlockPos::new(5, 70, 4), stone).unwrap();
        let f = vines(e);
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 70, 4))
            .unwrap());
        assert_eq!(vine_faces(e, at(&w, 4, 70, 4)), vec!["up"]);
        // only the block below: DOWN is skipped, nothing placed
        let mut w2 = flat(e, "minecraft:stone", 62, "minecraft:plains");
        w2.set_state(BlockPos::new(4, 69, 4), stone).unwrap();
        let ctx2 = FeatureCtx::new(e, &w2, None);
        assert!(!f
            .place(&ctx2, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 70, 4))
            .unwrap());
        assert_eq!(at(&w2, 4, 70, 4), e.air);
    }

    #[test]
    fn vines_need_an_empty_position_and_a_neighbour_with_a_full_face() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        let f = vines(e);
        let ctx = FeatureCtx::new(e, &w, None);
        // not empty: the stone surface itself
        assert!(!f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 62, 4))
            .unwrap());
        // an oak slab beside the position has no full face towards it
        let slab = state_with(e, "minecraft:oak_slab", &[("type", "bottom"), ("waterlogged", "false")]);
        w.set_state(BlockPos::new(5, 70, 4), slab).unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(!f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 70, 4))
            .unwrap());
    }

    #[test]
    fn vines_attach_to_the_face_of_the_neighbour_that_looks_back_at_them() {
        let e = env();
        let f = vines(e);
        // the block east of the position offers only its WEST face: the vine attaches (east side)
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        w.set_state(BlockPos::new(5, 70, 4), west_only_state(e)).unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 70, 4))
            .unwrap());
        assert_eq!(vine_faces(e, at(&w, 4, 70, 4)), vec!["east"]);
        // a neighbour that offers only its EAST face (away from the vine) does not carry it
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:plains");
        w.set_state(BlockPos::new(5, 70, 4), east_only_state(e)).unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(!f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(4, 70, 4))
            .unwrap());
    }
}
