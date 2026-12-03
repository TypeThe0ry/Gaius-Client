//! WP5 registration glue: the tree feature types of the kernel (see [`super::tree`]).

use super::cfg::Cfg;
use super::env::ExecEnv;
use super::feature::FeatureCtx;
use super::tree::fallen::{place_fallen, FallenCfg};
use super::tree::mushroom::{place_mushroom, MushroomCfg, MushroomKind};
use super::tree::place::{place_tree, TreeCfg};
use super::tree::shim::{self, Shim};
use super::{ExecError, Res};
use crate::features::pos::BlockPos;
use crate::features::random::BitRandom;

/// A compiled WP5 feature.
#[derive(Clone, Debug)]
pub enum Wp5Feature {
    Tree(Box<TreeCfg>),
    Fallen(Box<FallenCfg>),
    Mushroom(Box<MushroomCfg>),
    /// Oracle-only selector shim (inert unless `GAIUS_WP5_SELECTOR_SHIM=1`).
    Shim(Box<Shim>),
}

/// Feature types (`minecraft:` stripped) the WP5 module executes.
pub const WP5_TYPES: &[&str] = &["tree", "fallen_tree", "huge_red_mushroom", "huge_brown_mushroom"];

/// Compiles `ty` if WP5 owns it: `None` means "not mine", `Some(Ok(Err(name)))` a type of mine with a part that has
/// no body yet (skipped like an unimplemented type), `Some(Err(_))` an invalid configuration.
pub fn register_wp5(env: &ExecEnv, ty: &str, c: &Cfg<'_>) -> Option<Res<Result<Wp5Feature, String>>> {
    match ty {
        "tree" => Some(match TreeCfg::compile(env, c) {
            Ok(t) => Ok(Ok(Wp5Feature::Tree(Box::new(t)))),
            // a part without a body (a placer or decorator type that is not transcribed) behaves like an unimplemented type
            Err(ExecError::Unsupported(m) | ExecError::Registry(m)) => Ok(Err(format!("tree ({m})"))),
            Err(e) => Err(e),
        }),
        "fallen_tree" => Some(match FallenCfg::compile(env, c) {
            Ok(t) => Ok(Ok(Wp5Feature::Fallen(Box::new(t)))),
            Err(ExecError::Unsupported(m) | ExecError::Registry(m)) => Ok(Err(format!("fallen_tree ({m})"))),
            Err(e) => Err(e),
        }),
        "huge_red_mushroom" | "huge_brown_mushroom" => {
            let kind = if ty == "huge_red_mushroom" {
                MushroomKind::Red
            } else {
                MushroomKind::Brown
            };
            Some(match MushroomCfg::compile(env, kind, c) {
                Ok(m) => Ok(Ok(Wp5Feature::Mushroom(Box::new(m)))),
                Err(ExecError::Unsupported(m) | ExecError::Registry(m)) => Ok(Err(format!("{ty} ({m})"))),
                Err(e) => Err(e),
            })
        }
        "random_selector" | "simple_random_selector" | "random_boolean_selector" if shim::enabled() => {
            Shim::compile(env, ty, c).map(|r| r.map(|s| Ok(Wp5Feature::Shim(Box::new(s)))))
        }
        _ => None,
    }
}

impl Wp5Feature {
    /// `Feature.place(level, generator, random, pos)`.
    pub fn place<R: BitRandom>(&self, ctx: &FeatureCtx<'_>, rng: &mut R, pos: BlockPos) -> Res<bool> {
        match self {
            Self::Tree(t) => place_tree(t, ctx, rng, pos),
            Self::Fallen(f) => place_fallen(f, ctx, rng, pos),
            Self::Mushroom(m) => place_mushroom(m, ctx, rng, pos),
            Self::Shim(s) => s.place(ctx, rng, pos),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Tree(_) => "tree",
            Self::Fallen(_) => "fallen_tree",
            Self::Mushroom(_) => "huge_mushroom",
            Self::Shim(_) => "selector",
        }
    }
}
