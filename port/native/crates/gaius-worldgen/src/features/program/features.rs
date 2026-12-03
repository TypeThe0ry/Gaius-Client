//! 26.3 feature-family codec discriminators.
//!
//! This module keeps configuration parsing separate from type identification:
//! each successful result retains its complete, width-preserving [`Value`]
//! tree for later feature execution code.

use super::super::coverage::TypeKind;
use super::super::value::Value;
use super::types::{Discriminator, TypeParseError, TypedValue};

// Feature codec implementations registered by FeatureTypes in 26.3.
// mirror-of: net.minecraft.world.level.levelgen.feature.BambooFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.BlockBlobFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.BlockColumnFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.BlockPileFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.BlueIceFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.BonusChestFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.ChorusPlantFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.CoralClawFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.CoralTreeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.DeltaFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.DiskFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.EndGatewayFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.EndIslandFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.EndPlatformFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.EndPodiumFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.EndSpikeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.FallenTreeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.FillLayerFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.FossilFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SnowAndFreezeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.GeodeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeBrownMushroomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeFungusFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.HugeRedMushroomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.IcebergFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.LakeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.LargeDripstoneFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.MonsterRoomFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.MultifaceGrowthFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.ReplaceBlobsFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.NoOpFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.OreFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.OverlayFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.ProjectedRandomPatchySquare
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomBooleanSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomNeighborSpreadFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.RandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.ReplaceBlockFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.RootSystemFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.ScatteredOreFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SculkPatchFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SequenceFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SimpleBlockFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SimpleRandomSelectorFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SingleBlockPillarFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SpeleothemFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SpeleothemClusterFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SpikeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SpringFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.SteppedColumnClusterFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.TemplateFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.TreeFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.UnderwaterMagmaFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.VegetationPatchFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.VinesFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.VoidStartPlatformFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.WaterloggedVegetationPatchFeature
// mirror-of: net.minecraft.world.level.levelgen.feature.WeightedRandomSelectorFeature
// Foliage placer codec implementations.
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.BlobFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.SpruceFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.PineFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.AcaciaFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.BushFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.FancyFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.MegaJungleFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.MegaPineFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.DarkOakFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.RandomSpreadFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.CherryFoliagePlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.foliageplacers.PoplarFoliagePlacer
// Trunk placer codec implementations.
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.StraightTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.ForkingTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.GiantTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.MegaJungleTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.DarkOakTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.FancyTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.BendingTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.UpwardsBranchingTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.CherryTrunkPlacer
// mirror-of: net.minecraft.world.level.levelgen.feature.trunkplacers.PoplarTrunkPlacer
// Root placer codec implementations.
// mirror-of: net.minecraft.world.level.levelgen.feature.rootplacers.MangroveRootPlacer
// Tree decorator codec implementations.
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.TrunkVineDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.LeaveVineDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.PaleMossDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.CreakingHeartDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.CocoaDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.ShelfMushroomDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.BeehiveDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.AlterGroundDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.AttachedToLeavesDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.PlaceOnGroundDecorator
// mirror-of: net.minecraft.world.level.levelgen.feature.treedecorators.AttachedToLogsDecorator
// Feature-size codec implementations.
// mirror-of: net.minecraft.world.level.levelgen.feature.featuresize.TwoLayersFeatureSize
// mirror-of: net.minecraft.world.level.levelgen.feature.featuresize.ThreeLayersFeatureSize
// Block-state provider codec implementations.
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.CopyPropertiesProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.DualNoiseProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.NoiseProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.NoiseThresholdProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RandomBlockProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RandomizedIntStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RotatedBlockProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.RuleBasedStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.SimpleStateProvider
// mirror-of: net.minecraft.world.level.levelgen.feature.stateproviders.WeightedStateProvider

macro_rules! named_types {
    ($type_name:ident, { $($variant:ident => $name:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $type_name { $($variant),+ }

        impl $type_name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                let path = name.strip_prefix("minecraft:").unwrap_or(name);
                match path { $($name => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

named_types!(FeatureType, {
    Bamboo => "bamboo",
    BlockBlob => "block_blob",
    BlockColumn => "block_column",
    BlockPile => "block_pile",
    BlueIce => "blue_ice",
    BonusChest => "bonus_chest",
    ChorusPlant => "chorus_plant",
    CoralClaw => "coral_claw",
    CoralTree => "coral_tree",
    DeltaFeature => "delta_feature",
    Disk => "disk",
    EndGateway => "end_gateway",
    EndIsland => "end_island",
    EndPlatform => "end_platform",
    EndPodium => "end_podium",
    EndSpike => "end_spike",
    FallenTree => "fallen_tree",
    FillLayer => "fill_layer",
    Fossil => "fossil",
    FreezeTopLayer => "freeze_top_layer",
    Geode => "geode",
    HugeBrownMushroom => "huge_brown_mushroom",
    HugeFungus => "huge_fungus",
    HugeRedMushroom => "huge_red_mushroom",
    Iceberg => "iceberg",
    Lake => "lake",
    LargeDripstone => "large_dripstone",
    MonsterRoom => "monster_room",
    MultifaceGrowth => "multiface_growth",
    NetherrackReplaceBlobs => "netherrack_replace_blobs",
    NoOp => "no_op",
    Ore => "ore",
    Overlay => "overlay",
    ProjectedRandomPatchySquare => "projected_random_patchy_square",
    RandomBooleanSelector => "random_boolean_selector",
    RandomNeighborSpread => "random_neighbor_spread",
    RandomSelector => "random_selector",
    ReplaceSingleBlock => "replace_single_block",
    RootSystem => "root_system",
    ScatteredOre => "scattered_ore",
    SculkPatch => "sculk_patch",
    Sequence => "sequence",
    SimpleBlock => "simple_block",
    SimpleRandomSelector => "simple_random_selector",
    SingleBlockPillar => "single_block_pillar",
    Speleothem => "speleothem",
    SpeleothemCluster => "speleothem_cluster",
    Spike => "spike",
    SpringFeature => "spring_feature",
    SteppedColumnCluster => "stepped_column_cluster",
    Template => "template",
    Tree => "tree",
    UnderwaterMagma => "underwater_magma",
    VegetationPatch => "vegetation_patch",
    Vines => "vines",
    VoidStartPlatform => "void_start_platform",
    WaterloggedVegetationPatch => "waterlogged_vegetation_patch",
    WeightedRandomSelector => "weighted_random_selector",
});

named_types!(TrunkPlacerType, {
    Bending => "bending_trunk_placer",
    Cherry => "cherry_trunk_placer",
    DarkOak => "dark_oak_trunk_placer",
    Fancy => "fancy_trunk_placer",
    Forking => "forking_trunk_placer",
    Giant => "giant_trunk_placer",
    MegaJungle => "mega_jungle_trunk_placer",
    Poplar => "poplar_trunk_placer",
    Straight => "straight_trunk_placer",
    UpwardsBranching => "upwards_branching_trunk_placer",
});

named_types!(FoliagePlacerType, {
    Acacia => "acacia_foliage_placer",
    Blob => "blob_foliage_placer",
    Bush => "bush_foliage_placer",
    Cherry => "cherry_foliage_placer",
    DarkOak => "dark_oak_foliage_placer",
    Fancy => "fancy_foliage_placer",
    Jungle => "jungle_foliage_placer",
    MegaPine => "mega_pine_foliage_placer",
    Pine => "pine_foliage_placer",
    Poplar => "poplar_foliage_placer",
    RandomSpread => "random_spread_foliage_placer",
    Spruce => "spruce_foliage_placer",
});

named_types!(RootPlacerType, {
    Mangrove => "mangrove_root_placer",
});

named_types!(TreeDecoratorType, {
    AlterGround => "alter_ground",
    AttachedToLeaves => "attached_to_leaves",
    AttachedToLogs => "attached_to_logs",
    Beehive => "beehive",
    Cocoa => "cocoa",
    CreakingHeart => "creaking_heart",
    LeaveVine => "leave_vine",
    PaleMoss => "pale_moss",
    PlaceOnGround => "place_on_ground",
    ShelfMushroom => "shelf_mushroom",
    TrunkVine => "trunk_vine",
});

named_types!(FeatureSizeType, {
    ThreeLayers => "three_layers_feature_size",
    TwoLayers => "two_layers_feature_size",
});

named_types!(BlockStateProviderType, {
    CopyProperties => "copy_properties",
    DualNoise => "dual_noise",
    Noise => "noise",
    NoiseThreshold => "noise_threshold",
    RandomBlock => "random_block",
    RandomizedInt => "randomized_int",
    Rotated => "rotated",
    RuleBased => "rule_based",
    Simple => "simple",
    Weighted => "weighted",
});

fn discriminator_name<'a>(value: &'a Value, family: &'static str) -> Result<&'a str, TypeParseError> {
    let Value::Map(fields) = value else {
        return Err(TypeParseError {
            family,
            message: "expected a map with string `type`".into(),
        });
    };
    let mut matches = fields.iter().filter(|(field, _)| field == "type");
    let Some((_, value)) = matches.next() else {
        return Err(TypeParseError {
            family,
            message: "missing string `type` field".into(),
        });
    };
    if matches.next().is_some() {
        return Err(TypeParseError {
            family,
            message: "duplicate `type` field".into(),
        });
    }
    match value {
        Value::Str(name) => Ok(name),
        _ => Err(TypeParseError {
            family,
            message: "field `type` must be a string".into(),
        }),
    }
}

fn decode<T: Copy>(
    value: &Value,
    kind: TypeKind,
    family: &'static str,
    parse: fn(&str) -> Option<T>,
    lenient: bool,
) -> Result<TypedValue<T>, TypeParseError> {
    let name = discriminator_name(value, family)?;
    let discriminator = if let Some(known) = parse(name) {
        Discriminator::Known(known)
    } else if lenient {
        Discriminator::Unsupported(name.to_owned())
    } else {
        return Err(TypeParseError {
            family,
            message: format!("unknown {} type `{name}`", kind.as_str()),
        });
    };
    Ok(TypedValue {
        discriminator,
        value: value.clone(),
    })
}

macro_rules! parse_api {
    ($strict:ident, $lenient:ident, $ty:ident, $family:literal, $kind:expr) => {
        pub fn $strict(value: &Value) -> Result<TypedValue<$ty>, TypeParseError> {
            decode(value, $kind, $family, $ty::from_name, false)
        }
        pub fn $lenient(value: &Value) -> Result<TypedValue<$ty>, TypeParseError> {
            decode(value, $kind, $family, $ty::from_name, true)
        }
    };
}

parse_api!(
    decode_feature,
    decode_feature_lenient,
    FeatureType,
    "feature",
    TypeKind::Feature
);

/// Typed root view for configured feature programs.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureConfig {
    pub kind: FeatureType,
    pub value: Value,
}

impl FeatureConfig {
    /// Returns the stable vanilla codec discriminator name.
    pub fn type_name(&self) -> &'static str {
        self.kind.name()
    }

    /// Returns the original codec value tree for later execution decoding.
    pub fn value(&self) -> &Value {
        &self.value
    }
}

impl FeatureConfig {
    /// Decodes a configured feature root: strict discriminator, then the schema of the whole tree (unknown
    /// fields and missing required fields of any nested typed node are errors).
    pub fn decode(value: &Value) -> Result<Self, TypeParseError> {
        let parsed = decode_feature(value)?;
        super::schema::validate_program(super::ProgramKind::Configured, value, false)
            .map_err(|error| TypeParseError::new("feature", error.to_string()))?;
        let Discriminator::Known(kind) = parsed.discriminator else {
            unreachable!("strict feature decode cannot return Unsupported")
        };
        Ok(Self {
            kind,
            value: parsed.value,
        })
    }
}
parse_api!(
    decode_trunk_placer,
    decode_trunk_placer_lenient,
    TrunkPlacerType,
    "placer",
    TypeKind::Placer
);
parse_api!(
    decode_foliage_placer,
    decode_foliage_placer_lenient,
    FoliagePlacerType,
    "placer",
    TypeKind::Placer
);
parse_api!(
    decode_root_placer,
    decode_root_placer_lenient,
    RootPlacerType,
    "placer",
    TypeKind::Placer
);
parse_api!(
    decode_tree_decorator,
    decode_tree_decorator_lenient,
    TreeDecoratorType,
    "decorator",
    TypeKind::Decorator
);
parse_api!(
    decode_feature_size,
    decode_feature_size_lenient,
    FeatureSizeType,
    "size",
    TypeKind::Size
);
parse_api!(
    decode_block_state_provider,
    decode_block_state_provider_lenient,
    BlockStateProviderType,
    "provider",
    TypeKind::Provider
);

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(name: &str) -> Value {
        Value::Map(vec![("type".to_owned(), Value::Str(name.to_owned()))])
    }

    #[test]
    fn enum_counts_match_the_26_3_codec_bootstraps() {
        assert_eq!(FeatureType::ALL.len(), 58);
        assert_eq!(TrunkPlacerType::ALL.len(), 10);
        assert_eq!(FoliagePlacerType::ALL.len(), 12);
        assert_eq!(RootPlacerType::ALL.len(), 1);
        assert_eq!(TreeDecoratorType::ALL.len(), 11);
        assert_eq!(FeatureSizeType::ALL.len(), 2);
        assert_eq!(BlockStateProviderType::ALL.len(), 10);
    }

    #[test]
    fn strict_and_lenient_results_preserve_known_or_unknown_trees() {
        let tree = Value::Map(vec![
            ("type".to_owned(), Value::Str("minecraft:tree".to_owned())),
            ("minimum_size".to_owned(), Value::F32(0.75)),
        ]);
        // The discriminator decoder alone does not look at fields...
        let parsed = decode_feature(&tree).unwrap();
        assert_eq!(parsed.discriminator, Discriminator::Known(FeatureType::Tree));
        assert_eq!(parsed.value, tree);
        // ...the config view validates the schema, and this tree lacks the required tree fields.
        assert!(FeatureConfig::decode(&tree).is_err());
        let tree = Value::Map(vec![("type".to_owned(), Value::Str("minecraft:no_op".to_owned()))]);

        let unknown = typed("minecraft:future_feature");
        let error = decode_feature(&unknown).unwrap_err();
        assert!(error.to_string().contains("feature"));
        assert!(error.to_string().contains("minecraft:future_feature"));
        assert_eq!(
            decode_feature_lenient(&unknown).unwrap().discriminator,
            Discriminator::Unsupported("minecraft:future_feature".to_owned())
        );
        let config = FeatureConfig::decode(&tree).unwrap();
        assert_eq!(config.kind, FeatureType::NoOp);
        assert_eq!(config.type_name(), "no_op");
        assert_eq!(config.value, tree);
        let malformed = Value::Map(vec![("type".to_owned(), Value::I32(1))]);
        assert!(FeatureConfig::decode(&malformed).is_err());
        let unknown_field = Value::Map(vec![
            ("type".to_owned(), Value::Str("minecraft:no_op".to_owned())),
            ("unexpected".to_owned(), Value::I32(1)),
        ]);
        assert!(FeatureConfig::decode(&unknown_field).is_err());
    }

    #[test]
    fn every_family_has_strict_and_lenient_parsers() {
        assert_eq!(
            decode_trunk_placer(&typed("straight_trunk_placer"))
                .unwrap()
                .discriminator,
            Discriminator::Known(TrunkPlacerType::Straight)
        );
        assert_eq!(
            decode_foliage_placer(&typed("blob_foliage_placer"))
                .unwrap()
                .discriminator,
            Discriminator::Known(FoliagePlacerType::Blob)
        );
        assert_eq!(
            decode_root_placer(&typed("mangrove_root_placer"))
                .unwrap()
                .discriminator,
            Discriminator::Known(RootPlacerType::Mangrove)
        );
        assert_eq!(
            decode_tree_decorator(&typed("beehive")).unwrap().discriminator,
            Discriminator::Known(TreeDecoratorType::Beehive)
        );
        assert_eq!(
            decode_feature_size(&typed("two_layers_feature_size"))
                .unwrap()
                .discriminator,
            Discriminator::Known(FeatureSizeType::TwoLayers)
        );
        assert_eq!(
            decode_block_state_provider(&typed("simple")).unwrap().discriminator,
            Discriminator::Known(BlockStateProviderType::Simple)
        );
        assert!(
            decode_tree_decorator_lenient(&typed("future")).unwrap().discriminator
                == Discriminator::Unsupported("future".into())
        );
        assert!(
            decode_feature_size_lenient(&typed("future")).unwrap().discriminator
                == Discriminator::Unsupported("future".into())
        );
        assert!(
            decode_block_state_provider_lenient(&typed("future"))
                .unwrap()
                .discriminator
                == Discriminator::Unsupported("future".into())
        );
    }

    #[test]
    fn malformed_discriminator_is_rejected_in_both_modes() {
        let malformed = Value::Map(vec![("type".to_owned(), Value::I32(1))]);
        assert!(decode_feature_lenient(&Value::Null).is_err());
        assert!(decode_feature_lenient(&malformed)
            .unwrap_err()
            .to_string()
            .contains("must be a string"));
    }
}
