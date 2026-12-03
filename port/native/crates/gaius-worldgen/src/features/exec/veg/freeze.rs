//! `SnowAndFreezeFeature` (`freeze_top_layer`): for each of the 16x16 columns of the chunk freeze the surface water and
//! lay a snow layer where the biome temperature at that height says so, with `Biome.shouldFreeze`, `shouldSnow` and the
//! temperature model (`getHeightAdjustedTemperature`, `TemperatureModifier.FROZEN`). No random draws. The block light
//! layer is 0 in a chunk that has not been lit, so `getBrightness(BLOCK, pos) < 10` always holds.
//!
// mirror-of: net.minecraft.world.level.levelgen.feature.SnowAndFreezeFeature
// mirror-of: net.minecraft.world.level.biome.Biome
// mirror-of: net.minecraft.world.level.block.SnowLayerBlock

use super::common::{
    block_kind, collision_up_full, has_attach_bits, info_at, is_water_source_type, prop, try_with_prop,
};
use super::tables::BlockKind;
use super::Compiled;
use crate::features::biome_noise;
use crate::features::biomes::Biome;
use crate::features::exec::cfg::Cfg;
use crate::features::exec::env::{BlockSet, ExecEnv, StateId};
use crate::features::exec::feature::FeatureCtx;
use crate::features::exec::world::WorldView;
use crate::features::exec::{ExecError, Res, HM_MOTION_BLOCKING, HM_WORLD_SURFACE};
use crate::features::pos::BlockPos;
use crate::features::random::{mutant, BitRandom};

#[derive(Clone, Debug)]
pub struct Freeze {
    ice: StateId,
    snow: StateId,
    snow_block: u32,
    cannot_support_snow_layer: BlockSet,
    support_override_snow_layer: BlockSet,
}

pub fn compile(env: &ExecEnv, _ty: &str, _c: &Cfg<'_>) -> Res<Compiled<Freeze>> {
    if !has_attach_bits(env) {
        return Ok(Err(
            "freeze_top_layer (the image lacks the snow layer support bit)".into()
        ));
    }
    let (Ok(cannot), Ok(overriding)) = (
        env.tag("minecraft:cannot_support_snow_layer"),
        env.tag("minecraft:support_override_snow_layer"),
    ) else {
        return Ok(Err("freeze_top_layer (the snow layer tags are not baked)".into()));
    };
    Ok(Ok(Freeze::build(env, cannot.clone(), overriding.clone())?))
}

impl Freeze {
    /// The feature with explicit `cannot_support_snow_layer` / `support_override_snow_layer` block sets.
    pub fn build(env: &ExecEnv, cannot: BlockSet, overriding: BlockSet) -> Res<Self> {
        let snow_block = env.block_index("minecraft:snow")?;
        Ok(Self {
            ice: env.default_state(env.block_index("minecraft:ice")?)?,
            snow: env.default_state(snow_block)?,
            snow_block,
            cannot_support_snow_layer: cannot,
            support_override_snow_layer: overriding,
        })
    }
}

/// `TemperatureModifier.FROZEN.modifyTemperature(pos, temperature)`.
fn frozen_modifier(x: i32, z: i32, temperature: f32) -> f32 {
    let (fx, fz) = (f64::from(x), f64::from(z));
    let frozen = f64::from(biome_noise::frozen(fx * 0.05, fz * 0.05) * 7.0f32);
    let border = f64::from(biome_noise::information(
        fx * if crate::features::random::mutant("audit6-freeze-border-scale") {
            0.25
        } else {
            0.2
        },
        fz * 0.2,
    ));
    if frozen + border < 0.3 {
        let info = f64::from(biome_noise::information(fx * 0.09, fz * 0.09));
        if info < 0.8 {
            return 0.2f32;
        }
    }
    temperature
}

/// `Biome.getHeightAdjustedTemperature(pos, seaLevel)` (`getTemperature` only memoises it).
pub fn height_adjusted_temperature(biome: &Biome, pos: BlockPos, sea_level: i32) -> f32 {
    let base = biome.temperature;
    let temperature = if biome.frozen_temperature_modifier && !mutant("freeze-frozen-modifier-ignored") {
        frozen_modifier(pos.x, pos.z, base)
    } else {
        base
    };
    let limit = sea_level.wrapping_add(17);
    if pos.y > limit && !mutant("freeze-temperature-ignores-height") {
        let noise =
            biome_noise::temperature(f64::from(pos.x as f32 / 8.0f32), f64::from(pos.z as f32 / 8.0f32)) * 8.0f32;
        temperature - ((noise + pos.y as f32 - limit as f32) * 0.05f32) / 40.0f32
    } else {
        temperature
    }
}

/// `Biome.warmEnoughToRain(pos, seaLevel)`: `temperature >= 0.15F`.
pub fn warm_enough_to_rain(biome: &Biome, pos: BlockPos, sea_level: i32) -> bool {
    let t = height_adjusted_temperature(biome, pos, sea_level);
    if mutant("freeze-warm-threshold-exclusive") {
        t > 0.15f32
    } else {
        t >= 0.15f32
    }
}

impl Freeze {
    pub fn type_name(&self) -> &'static str {
        "freeze_top_layer"
    }

    /// `LevelReader.isInsideBuildHeight(y)`.
    fn inside_build_height(&self, ctx: &FeatureCtx<'_>, y: i32) -> bool {
        !ctx.pctx.is_outside_build_height(y)
    }

    /// `Biome.shouldFreeze(level, pos, false)`.
    fn should_freeze(&self, ctx: &FeatureCtx<'_>, biome: &Biome, pos: BlockPos) -> Res<bool> {
        if warm_enough_to_rain(biome, pos, ctx.world.sea_level()) {
            return Ok(false);
        }
        if self.inside_build_height(ctx, pos.y) {
            // `getBrightness(LightLayer.BLOCK, pos) < 10`: 0 in an unlit chunk
            let info = info_at(ctx, pos)?;
            if is_water_source_type(ctx.env, info) && block_kind(ctx.env, info) == BlockKind::Liquid {
                ctx.world.record_brightness_read(pos, true);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `SnowLayerBlock.canSurvive` of `Blocks.SNOW.defaultBlockState()` at `pos`.
    fn snow_can_survive(&self, ctx: &FeatureCtx<'_>, pos: BlockPos) -> Res<bool> {
        let below_state = super::common::state_at(ctx, pos.below())?;
        let below = ctx.env.state(below_state)?;
        if self.cannot_support_snow_layer.contains(below.block) {
            return Ok(false);
        }
        if self.support_override_snow_layer.contains(below.block) {
            return Ok(true);
        }
        Ok(collision_up_full(below)
            || (below.block == self.snow_block && prop(ctx.env, below_state, "layers") == Some("8")))
    }

    /// `Biome.shouldSnow(level, pos)`.
    fn should_snow(&self, ctx: &FeatureCtx<'_>, biome: &Biome, pos: BlockPos) -> Res<bool> {
        // `getPrecipitationAt(pos, seaLevel) == SNOW`: precipitation and cold enough
        if !biome.has_precipitation || warm_enough_to_rain(biome, pos, ctx.world.sea_level()) {
            return Ok(false);
        }
        if self.inside_build_height(ctx, pos.y) {
            let info = info_at(ctx, pos)?;
            if info.is_air() || info.block == self.snow_block {
                let survives = mutant("freeze-snow-skips-can-survive") || self.snow_can_survive(ctx, pos)?;
                if survives {
                    ctx.world.record_brightness_read(pos, true);
                }
                return Ok(survives);
            }
        }
        Ok(false)
    }

    pub fn place(&self, ctx: &FeatureCtx<'_>, rng: &mut impl BitRandom, origin: BlockPos) -> Res<bool> {
        let env = ctx.env;
        let kind = if mutant("freeze-heightmap-world-surface") {
            HM_WORLD_SURFACE
        } else {
            HM_MOTION_BLOCKING
        };
        for a in 0..16i32 {
            for b in 0..16i32 {
                let (dx, dz) = if mutant("freeze-columns-z-outer") {
                    (b, a)
                } else {
                    (a, b)
                };
                let x = origin.x.checked_add(dx).ok_or(ExecError::Bound("freeze x".into()))?;
                let z = origin.z.checked_add(dz).ok_or(ExecError::Bound("freeze z".into()))?;
                let y = ctx.world.heightmap(kind, x, z)?;
                let pos = BlockPos::new(x, y, z);
                let below = pos.below();
                let biome_id = ctx.world.biome(pos)?;
                let bi = env
                    .biome_index(biome_id)
                    .ok_or_else(|| ExecError::Registry(format!("biome {biome_id} is not in FBIO")))?;
                let biome = env
                    .ir
                    .biomes
                    .biomes
                    .get(bi as usize)
                    .ok_or_else(|| ExecError::Registry("biome index".into()))?;
                if self.should_freeze(ctx, biome, below)? {
                    let at = if mutant("freeze-ice-at-pos") { pos } else { below };
                    ctx.set_block(&*rng, at, self.ice, 2)?;
                }
                if self.should_snow(ctx, biome, pos)? {
                    ctx.set_block(&*rng, pos, self.snow, 2)?;
                    let below_state = super::common::state_at(ctx, below)?;
                    if prop(env, below_state, "snowy").is_some() && !mutant("freeze-snowy-not-set") {
                        let snowy = try_with_prop(env, below_state, "snowy", "true");
                        ctx.set_block(&*rng, below, snowy, 2)?;
                    }
                }
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::exec::testing_wp4::ScriptedRandom;
    use crate::features::exec::veg::common::test_support::*;
    use crate::features::exec::world::SnapshotWorld;

    fn block_set(e: &ExecEnv, names: &[&str]) -> BlockSet {
        e.block_set(&crate::features::value::Value::List(
            names.iter().map(|n| s(n)).collect(),
        ))
        .unwrap()
    }

    /// The feature with the vanilla contents of the two snow layer tags (the committed image may predate them).
    fn feature(e: &ExecEnv) -> Freeze {
        Freeze::build(
            e,
            block_set(e, &["minecraft:ice", "minecraft:packed_ice", "minecraft:barrier"]),
            block_set(e, &["minecraft:honey_block", "minecraft:soul_sand", "minecraft:mud"]),
        )
        .unwrap()
    }

    fn biome<'a>(e: &'a ExecEnv, name: &str) -> &'a Biome {
        e.ir.biomes.biomes.iter().find(|b| b.name == name).expect("biome")
    }

    fn grass() -> &'static str {
        "minecraft:grass_block"
    }

    #[test]
    fn snow_covers_every_column_in_x_outer_z_inner_order_and_marks_the_grass_snowy() {
        let e = env();
        let w = flat(e, grass(), 62, "minecraft:snowy_plains");
        let f = feature(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        let mut rng = ScriptedRandom::new(&[]);
        assert!(f.place(&ctx, &mut rng, BlockPos::new(0, -64, 0)).unwrap());
        assert_eq!(rng.draws, 0);
        let writes = region_writes(&w);
        assert_eq!(writes.len(), 512, "a snow layer and a snowy grass block per column");
        let snow = state_of(e, "minecraft:snow");
        let snowy = state_with(e, grass(), &[("snowy", "true")]);
        assert_eq!(writes[0], (BlockPos::new(0, 63, 0), snow, 2));
        assert_eq!(writes[1], (BlockPos::new(0, 62, 0), snowy, 2));
        assert_eq!(writes[2].0, BlockPos::new(0, 63, 1), "z is the inner loop");
        assert_eq!(writes[32].0, BlockPos::new(1, 63, 0));
        assert_eq!(at(&w, 15, 63, 15), snow);
        assert_eq!(at(&w, 15, 62, 15), snowy);
        assert_eq!(at(&w, 16, 63, 0), e.air, "only the 16x16 columns of the chunk");
    }

    #[test]
    fn a_warm_biome_gets_neither_ice_nor_snow() {
        let e = env();
        let w = flat(e, grass(), 62, "minecraft:plains");
        let f = feature(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(0, -64, 0))
            .unwrap());
        assert!(region_writes(&w).is_empty());
    }

    #[test]
    fn surface_water_freezes_below_the_surface_position_and_ice_cannot_carry_snow() {
        let e = env();
        let mut w = flat(e, "minecraft:stone", 61, "minecraft:snowy_plains");
        let water = state_of(e, "minecraft:water");
        fill(&mut w, BlockPos::new(0, 62, 0), BlockPos::new(15, 62, 15), water);
        // the flowing water of level 1 at (3, 62, 3) has the flowing fluid type and does not freeze
        let flowing = state_with(e, "minecraft:water", &[("level", "1")]);
        w.set_state(BlockPos::new(3, 62, 3), flowing).unwrap();
        for chunk in 0..9 {
            for kind in 0..6u8 {
                w.set_heightmap(chunk, kind, vec![63; 256]).unwrap();
            }
        }
        let f = feature(e);
        let ctx = FeatureCtx::new(e, &w, None);
        w.begin_write_trace(true);
        assert!(f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(0, -64, 0))
            .unwrap());
        let ice = state_of(e, "minecraft:ice");
        let writes = region_writes(&w);
        assert_eq!(
            writes[0],
            (BlockPos::new(0, 62, 0), ice, 2),
            "ice goes at the position below the surface"
        );
        assert_eq!(
            writes[1],
            (BlockPos::new(0, 62, 1), ice, 2),
            "ice is in cannot_support_snow_layer: no snow on the fresh ice"
        );
        assert_eq!(at(&w, 0, 63, 0), e.air);
        assert_eq!(at(&w, 3, 62, 3), flowing);
        assert_eq!(
            at(&w, 3, 63, 3),
            e.air,
            "flowing water has no collision face to carry a snow layer"
        );
    }

    #[test]
    fn the_motion_blocking_heightmap_selects_the_surface() {
        let e = env();
        let mut w = flat(e, grass(), 62, "minecraft:snowy_plains");
        for chunk in 0..9 {
            w.set_heightmap(chunk, crate::features::exec::HM_WORLD_SURFACE, vec![70; 256])
                .unwrap();
        }
        let f = feature(e);
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(f
            .place(&ctx, &mut ScriptedRandom::new(&[]), BlockPos::new(0, -64, 0))
            .unwrap());
        assert_eq!(at(&w, 5, 63, 5), state_of(e, "minecraft:snow"));
        assert_eq!(at(&w, 5, 70, 5), e.air);
    }

    #[test]
    fn snow_layer_survival_follows_the_tags_the_collision_face_and_the_eight_layer_rule() {
        let e = env();
        let f = feature(e);
        let b = biome(e, "minecraft:snowy_plains");
        type Case = (&'static str, Vec<(&'static str, &'static str)>, bool);
        let cases: [Case; 7] = [
            ("minecraft:grass_block", vec![], true),
            ("minecraft:packed_ice", vec![], false),
            ("minecraft:soul_sand", vec![], true),
            ("minecraft:honey_block", vec![], true),
            ("minecraft:snow", vec![("layers", "8")], true),
            ("minecraft:snow", vec![("layers", "7")], false),
            (
                "minecraft:oak_slab",
                vec![("type", "bottom"), ("waterlogged", "false")],
                false,
            ),
        ];
        for (name, props, want) in cases {
            let mut w = flat(e, "minecraft:stone", 62, "minecraft:snowy_plains");
            w.set_state(BlockPos::new(4, 63, 4), state_with(e, name, &props))
                .unwrap();
            let ctx = FeatureCtx::new(e, &w, None);
            assert_eq!(
                f.should_snow(&ctx, b, BlockPos::new(4, 64, 4)).unwrap(),
                want,
                "{name} {props:?}"
            );
        }
        // air below: no support
        let w = flat(e, "minecraft:stone", 62, "minecraft:snowy_plains");
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(!f.should_snow(&ctx, b, BlockPos::new(4, 70, 4)).unwrap());
        // the position itself: air or snow qualify, anything else does not
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:snowy_plains");
        w.set_state(BlockPos::new(4, 63, 4), state_of(e, "minecraft:snow"))
            .unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(f.should_snow(&ctx, b, BlockPos::new(4, 63, 4)).unwrap());
        assert!(
            !f.should_snow(&ctx, b, BlockPos::new(4, 62, 4)).unwrap(),
            "stone is neither air nor snow"
        );
    }

    #[test]
    fn precipitation_is_required_for_snow_but_not_for_ice() {
        let e = env();
        let f = feature(e);
        let mut dry = biome(e, "minecraft:snowy_plains").clone();
        dry.has_precipitation = false;
        let w = flat(e, "minecraft:stone", 62, "minecraft:snowy_plains");
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(!f.should_snow(&ctx, &dry, BlockPos::new(4, 63, 4)).unwrap());
        assert!(f
            .should_snow(&ctx, biome(e, "minecraft:snowy_plains"), BlockPos::new(4, 63, 4))
            .unwrap());
        let mut w = flat(e, "minecraft:stone", 62, "minecraft:snowy_plains");
        w.set_state(BlockPos::new(4, 62, 4), state_of(e, "minecraft:water"))
            .unwrap();
        let ctx = FeatureCtx::new(e, &w, None);
        assert!(f.should_freeze(&ctx, &dry, BlockPos::new(4, 62, 4)).unwrap());
    }

    #[test]
    fn the_temperature_threshold_is_inclusive_and_height_cools_the_air_above_sea_level_plus_17() {
        let e = env();
        let mut b = biome(e, "minecraft:plains").clone();
        b.frozen_temperature_modifier = false;
        b.temperature = 0.15;
        assert!(
            warm_enough_to_rain(&b, BlockPos::new(0, 63, 0), 63),
            "0.15 is warm enough"
        );
        b.temperature = 0.149_999_99;
        assert!(!warm_enough_to_rain(&b, BlockPos::new(0, 63, 0), 63));
        b.temperature = 0.8;
        let low = BlockPos::new(100, 80, 40);
        assert_eq!(
            height_adjusted_temperature(&b, low, 63),
            0.8,
            "y = sea + 17 is not above the limit"
        );
        let high = BlockPos::new(100, 200, 40);
        let n = biome_noise::temperature(f64::from(100.0f32 / 8.0), f64::from(40.0f32 / 8.0)) * 8.0f32;
        let want = 0.8f32 - ((n + 200.0f32 - 80.0f32) * 0.05f32) / 40.0f32;
        assert_eq!(height_adjusted_temperature(&b, high, 63), want);
        assert!(
            want < 0.8 - 0.1,
            "{want}: 120 blocks above the limit cool by about 0.15"
        );
    }

    #[test]
    fn the_frozen_modifier_is_either_the_base_temperature_or_0_2() {
        let e = env();
        let mut b = biome(e, "minecraft:plains").clone();
        b.temperature = 0.9;
        b.frozen_temperature_modifier = true;
        let (mut cold, mut base) = (0, 0);
        for i in 0..4000 {
            let t = height_adjusted_temperature(&b, BlockPos::new(i * 7 - 9000, 64, i * 13 - 20000), 63);
            if t == 0.2f32 {
                cold += 1;
            } else {
                assert_eq!(t, 0.9);
                base += 1;
            }
        }
        assert!(cold > 100 && base > 100, "cold {cold} base {base}");
        b.frozen_temperature_modifier = false;
        assert_eq!(height_adjusted_temperature(&b, BlockPos::new(1, 64, 1), 63), 0.9);
    }

    #[test]
    fn frozen_border_uses_the_vanilla_point_two_noise_scale() {
        // Fresh JVM Biome.FROZEN_TEMPERATURE_NOISE / BIOME_INFO_NOISE samples.
        // Each coordinate distinguishes x * 0.2 from x * 0.25 at the frozen branch.
        for (x, z, expected) in [
            (-100, -100, 0.2f32),
            (-100, -99, 0.2),
            (-100, -98, 0.2),
            (-100, -71, 0.9),
        ] {
            assert_eq!(frozen_modifier(x, z, 0.9), expected, "({x}, {z})");
        }
    }

    #[test]
    fn freeze_without_the_baker_bits_is_reported_missing_not_broken() {
        // an environment whose image lacks the bits: the committed image before the baker change
        let e = env();
        let v = crate::features::value::Value::Map(Vec::new());
        let c = crate::features::exec::cfg::cfg(&v, "freeze").unwrap();
        // with bits (patched or baked) it compiles or reports the missing tags, never errors
        assert!(compile(e, "freeze_top_layer", &c).is_ok());
        let _: &SnapshotWorld = &flat(e, grass(), 62, "minecraft:plains");
    }
}
