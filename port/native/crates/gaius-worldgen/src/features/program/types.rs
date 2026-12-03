//! Typed discriminator names used by the FEATURES value-tree loader.
//!
//! This module identifies codec variants but deliberately retains the full
//! raw [`Value`](super::super::value::Value) tree. Feature-specific modules can
//! add configuration parsing without losing scalar widths or unknown fields.

// mirror-of: net.minecraft.world.level.levelgen.placement.BiomeFilter
// mirror-of: net.minecraft.world.level.levelgen.placement.BlockPredicateFilter
// mirror-of: net.minecraft.world.level.levelgen.placement.CountPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.CountOnEveryLayerPlacement
// mirror-of: net.minecraft.world.level.levelgen.feature.CuboidPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.EnvironmentScanPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.FixedPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.HeightRangePlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.HeightmapPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.InSquarePlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.NoiseBasedCountPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.NoiseThresholdCountPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.OffsetPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.RandomChancePlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.RandomlySelectedPlacement
// mirror-of: net.minecraft.world.level.levelgen.placement.RarityFilter
// mirror-of: net.minecraft.world.level.levelgen.placement.SurfaceRelativeThresholdFilter
// mirror-of: net.minecraft.world.level.levelgen.placement.SurfaceWaterDepthFilter
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.AllOfPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.AnyOfPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.HasSturdyFacePredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.HeightRangePredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.InsideWorldBoundsPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingBiomesPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingBlockTagPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingBlocksPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.MatchingFluidsPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.NotPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.ReplaceablePredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.SolidPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.TrueBlockPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.UnobstructedPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.VolumeMatchPredicate
// mirror-of: net.minecraft.world.level.levelgen.blockpredicates.WouldSurvivePredicate
// mirror-of: net.minecraft.util.valueproviders.BiasedToBottomInt
// mirror-of: net.minecraft.util.valueproviders.ClampedInt
// mirror-of: net.minecraft.util.valueproviders.ClampedNormalInt
// mirror-of: net.minecraft.util.valueproviders.ConstantInt
// mirror-of: net.minecraft.util.valueproviders.TrapezoidInt
// mirror-of: net.minecraft.util.valueproviders.UniformInt
// mirror-of: net.minecraft.util.valueproviders.VeryBiasedToBottomInt
// mirror-of: net.minecraft.util.valueproviders.WeightedListInt
// mirror-of: net.minecraft.util.valueproviders.ClampedNormalFloat
// mirror-of: net.minecraft.util.valueproviders.ConstantFloat
// mirror-of: net.minecraft.util.valueproviders.TrapezoidFloat
// mirror-of: net.minecraft.util.valueproviders.UniformFloat
// mirror-of: net.minecraft.world.level.levelgen.heightproviders.BiasedToBottomHeight
// mirror-of: net.minecraft.world.level.levelgen.heightproviders.ConstantHeight
// mirror-of: net.minecraft.world.level.levelgen.heightproviders.TrapezoidHeight
// mirror-of: net.minecraft.world.level.levelgen.heightproviders.UniformHeight
// mirror-of: net.minecraft.world.level.levelgen.heightproviders.VeryBiasedToBottomHeight
// mirror-of: net.minecraft.world.level.levelgen.heightproviders.WeightedListHeight
// mirror-of: net.minecraft.world.level.levelgen.VerticalAnchor
// mirror-of: net.minecraft.world.level.levelgen.VerticalAnchor$Absolute
// mirror-of: net.minecraft.world.level.levelgen.VerticalAnchor$AboveBottom
// mirror-of: net.minecraft.world.level.levelgen.VerticalAnchor$BelowTop
// mirror-of: net.minecraft.world.level.levelgen.VerticalAnchor$RelativeToSeaLevel

use core::fmt;

use super::super::coverage::TypeKind;
use super::super::value::Value;

/// A discriminator known to the current model, or a name retained for a
/// lenient coverage report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Discriminator<T> {
    Known(T),
    Unsupported(String),
}

/// A value tree paired with its decoded discriminator. The raw tree remains
/// authoritative until a feature-specific decoder consumes it.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedValue<T> {
    pub discriminator: Discriminator<T>,
    pub value: Value,
}

/// Error produced when a known codec family has a malformed or unrecognized
/// discriminator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeParseError {
    pub family: &'static str,
    pub message: String,
}

impl TypeParseError {
    pub(crate) fn new(family: &'static str, message: impl Into<String>) -> Self {
        Self {
            family,
            message: message.into(),
        }
    }
}

/// Rejects fields that are not part of a known vanilla codec schema.
/// Callers pass the complete allowed field set for the selected discriminator.
pub fn reject_unknown_fields(value: &Value, family: &'static str, allowed: &[&str]) -> Result<(), TypeParseError> {
    let Value::Map(fields) = value else {
        return Err(TypeParseError::new(family, "expected a map"));
    };
    for (field, _) in fields {
        if !allowed.iter().any(|candidate| *candidate == field) {
            return Err(TypeParseError::new(family, format!("unknown field `{field}`")));
        }
    }
    Ok(())
}

impl fmt::Display for TypeParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.family, self.message)
    }
}

impl std::error::Error for TypeParseError {}

macro_rules! named_types {
    ($type_name:ident, $all_name:ident, $family:literal, { $($variant:ident => $name:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $type_name {
            $($variant),+
        }

        impl $type_name {
            pub const $all_name: &'static [Self] = &[$(Self::$variant),+];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }

            /// Resolves either a namespaced vanilla name or its registry path.
            /// Names from other namespaces are intentionally not accepted.
            pub fn from_name(name: &str) -> Option<Self> {
                let path = name.strip_prefix("minecraft:").unwrap_or(name);
                match path {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub const fn family() -> &'static str {
                $family
            }
        }
    };
}

named_types!(PlacementType, ALL, "placement", {
    Biome => "biome",
    BlockPredicateFilter => "block_predicate_filter",
    Count => "count",
    CountOnEveryLayer => "count_on_every_layer",
    Cuboid => "cuboid",
    EnvironmentScan => "environment_scan",
    FixedPlacement => "fixed_placement",
    HeightRange => "height_range",
    Heightmap => "heightmap",
    InSquare => "in_square",
    NoiseBasedCount => "noise_based_count",
    NoiseThresholdCount => "noise_threshold_count",
    Offset => "offset",
    RandomChance => "random_chance",
    RandomlySelected => "randomly_selected",
    RarityFilter => "rarity_filter",
    SurfaceRelativeThresholdFilter => "surface_relative_threshold_filter",
    SurfaceWaterDepthFilter => "surface_water_depth_filter",
});

named_types!(BlockPredicateType, ALL, "predicate", {
    AllOf => "all_of",
    AnyOf => "any_of",
    HasSturdyFace => "has_sturdy_face",
    HeightRange => "height_range",
    InsideWorldBounds => "inside_world_bounds",
    MatchingBiomes => "matching_biomes",
    MatchingBlockTag => "matching_block_tag",
    MatchingBlocks => "matching_blocks",
    MatchingFluids => "matching_fluids",
    Not => "not",
    Replaceable => "replaceable",
    Solid => "solid",
    True => "true",
    Unobstructed => "unobstructed",
    VolumeMatch => "volume_match",
    WouldSurvive => "would_survive",
});

named_types!(IntProviderType, ALL, "integer provider", {
    BiasedToBottom => "biased_to_bottom",
    Clamped => "clamped",
    ClampedNormal => "clamped_normal",
    Constant => "constant",
    Trapezoid => "trapezoid",
    Uniform => "uniform",
    VeryBiasedToBottom => "very_biased_to_bottom",
    WeightedList => "weighted_list",
});

named_types!(FloatProviderType, ALL, "float provider", {
    ClampedNormal => "clamped_normal",
    Constant => "constant",
    Trapezoid => "trapezoid",
    Uniform => "uniform",
});

named_types!(HeightProviderType, ALL, "height provider", {
    BiasedToBottom => "biased_to_bottom",
    Constant => "constant",
    Trapezoid => "trapezoid",
    Uniform => "uniform",
    VeryBiasedToBottom => "very_biased_to_bottom",
    WeightedList => "weighted_list",
});

/// Typed view of a placement modifier. The discriminator remains available
/// while the codec value is retained for family-specific decoding.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacementConfig {
    /// Vanilla placement registry discriminator.
    pub kind: PlacementType,
    /// Original codec fields, preserving scalar widths and registry names.
    pub fields: Vec<(String, Value)>,
}

impl PlacementConfig {
    /// Returns the stable vanilla placement discriminator name.
    pub fn type_name(&self) -> &'static str {
        self.kind.name()
    }
    pub fn decode(value: &Value) -> Result<Self, TypeParseError> {
        let parsed = decode_placement(value)?;
        super::schema::check_node(TypeKind::Placement, value)
            .map_err(|error| TypeParseError::new("placement", error.to_string()))?;
        let Discriminator::Known(kind) = parsed.discriminator else {
            unreachable!("strict placement decode cannot return Unsupported")
        };
        let Value::Map(fields) = parsed.value else {
            unreachable!("placement discriminator requires a map")
        };
        Ok(Self { kind, fields })
    }
}

/// Typed view of a block predicate codec value for execution packages.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockPredicateConfig {
    /// Vanilla block-predicate registry discriminator.
    pub kind: BlockPredicateType,
    /// Original codec fields for the selected predicate.
    pub fields: Vec<(String, Value)>,
}

impl BlockPredicateConfig {
    pub fn decode(value: &Value) -> Result<Self, TypeParseError> {
        let parsed = decode_block_predicate(value)?;
        super::schema::check_node(TypeKind::BlockPredicate, value)
            .map_err(|error| TypeParseError::new("predicate", error.to_string()))?;
        let Discriminator::Known(kind) = parsed.discriminator else {
            unreachable!("strict predicate decode cannot return Unsupported")
        };
        let Value::Map(fields) = parsed.value else {
            unreachable!("predicate discriminator requires a map")
        };
        Ok(Self { kind, fields })
    }
}

fn discriminator_name<'a>(value: &'a Value, family: &'static str) -> Result<&'a str, TypeParseError> {
    let Value::Map(fields) = value else {
        return Err(TypeParseError::new(family, "expected a map with a string `type` field"));
    };
    let mut type_fields = fields.iter().filter(|(key, _)| key == "type");
    let Some((_, type_value)) = type_fields.next() else {
        return Err(TypeParseError::new(family, "missing string `type` field"));
    };
    if type_fields.next().is_some() {
        return Err(TypeParseError::new(family, "duplicate `type` field"));
    }
    let Value::Str(name) = type_value else {
        return Err(TypeParseError::new(family, "field `type` must be a string"));
    };
    Ok(name)
}

fn decode<T: Copy>(
    value: &Value,
    family: &'static str,
    kind: TypeKind,
    parse: fn(&str) -> Option<T>,
    lenient: bool,
) -> Result<TypedValue<T>, TypeParseError> {
    let name = discriminator_name(value, family)?;
    let discriminator = if let Some(known) = parse(name) {
        Discriminator::Known(known)
    } else if lenient {
        Discriminator::Unsupported(name.to_owned())
    } else {
        return Err(TypeParseError::new(
            family,
            format!("unknown {} type `{name}`", kind.as_str()),
        ));
    };
    Ok(TypedValue {
        discriminator,
        value: value.clone(),
    })
}

macro_rules! decode_functions {
    ($strict:ident, $lenient:ident, $type_name:ident, $family:literal, $kind:expr) => {
        pub fn $strict(value: &Value) -> Result<TypedValue<$type_name>, TypeParseError> {
            decode(value, $family, $kind, $type_name::from_name, false)
        }

        pub fn $lenient(value: &Value) -> Result<TypedValue<$type_name>, TypeParseError> {
            decode(value, $family, $kind, $type_name::from_name, true)
        }
    };
}

decode_functions!(
    decode_placement,
    decode_placement_lenient,
    PlacementType,
    "placement",
    TypeKind::Placement
);
decode_functions!(
    decode_block_predicate,
    decode_block_predicate_lenient,
    BlockPredicateType,
    "block predicate",
    TypeKind::BlockPredicate
);
/// Decodes an integer provider, including its optimized bare-integer constant
/// representation.
pub fn decode_int_provider(value: &Value) -> Result<TypedValue<IntProviderType>, TypeParseError> {
    decode_int_provider_impl(value, false)
}

/// Lenient integer-provider decoding retains unknown named variants.
pub fn decode_int_provider_lenient(value: &Value) -> Result<TypedValue<IntProviderType>, TypeParseError> {
    decode_int_provider_impl(value, true)
}

fn decode_int_provider_impl(value: &Value, lenient: bool) -> Result<TypedValue<IntProviderType>, TypeParseError> {
    if matches!(value, Value::I32(_)) {
        return Ok(TypedValue {
            discriminator: Discriminator::Known(IntProviderType::Constant),
            value: value.clone(),
        });
    }
    decode(
        value,
        "integer provider",
        TypeKind::Provider,
        IntProviderType::from_name,
        lenient,
    )
}

/// Decodes a float provider, including its optimized bare-float constant
/// representation.
pub fn decode_float_provider(value: &Value) -> Result<TypedValue<FloatProviderType>, TypeParseError> {
    decode_float_provider_impl(value, false)
}

/// Lenient float-provider decoding retains unknown named variants.
pub fn decode_float_provider_lenient(value: &Value) -> Result<TypedValue<FloatProviderType>, TypeParseError> {
    decode_float_provider_impl(value, true)
}

fn decode_float_provider_impl(value: &Value, lenient: bool) -> Result<TypedValue<FloatProviderType>, TypeParseError> {
    if matches!(value, Value::F32(_)) {
        return Ok(TypedValue {
            discriminator: Discriminator::Known(FloatProviderType::Constant),
            value: value.clone(),
        });
    }
    decode(
        value,
        "float provider",
        TypeKind::Provider,
        FloatProviderType::from_name,
        lenient,
    )
}

decode_functions!(
    decode_height_provider,
    decode_height_provider_lenient,
    HeightProviderType,
    "height provider",
    TypeKind::Provider
);

/// A parsed `VerticalAnchor` codec alternative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAnchor {
    Absolute(i32),
    AboveBottom(i32),
    BelowTop(i32),
    RelativeToSeaLevel(i32),
}

/// Family-dispatched provider view used by loaders when a codec field may be
/// an integer, float, or height provider.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderConfig {
    Int(TypedValue<IntProviderType>),
    Float(TypedValue<FloatProviderType>),
    Height(TypedValue<HeightProviderType>),
}

impl ProviderConfig {
    /// Returns the provider family discriminator.
    pub fn family(&self) -> &'static str {
        match self {
            Self::Int(_) => "integer provider",
            Self::Float(_) => "float provider",
            Self::Height(_) => "height provider",
        }
    }

    /// Returns the original typed value tree for diagnostics and re-encoding.
    pub fn value(&self) -> &Value {
        match self {
            Self::Int(v) => &v.value,
            Self::Float(v) => &v.value,
            Self::Height(v) => &v.value,
        }
    }

    pub fn int(value: &Value) -> Result<Self, TypeParseError> {
        decode_int_provider(value).map(Self::Int)
    }
    pub fn float(value: &Value) -> Result<Self, TypeParseError> {
        decode_float_provider(value).map(Self::Float)
    }
    pub fn height(value: &Value) -> Result<Self, TypeParseError> {
        decode_height_provider(value).map(Self::Height)
    }
}

impl VerticalAnchor {
    /// Parses the singleton-map encoding used by the vanilla codec.
    pub fn decode(value: &Value) -> Result<Self, TypeParseError> {
        let Value::Map(fields) = value else {
            return Err(TypeParseError::new("vertical anchor", "expected a one-field map"));
        };
        if fields.len() != 1 {
            return Err(TypeParseError::new(
                "vertical anchor",
                "expected exactly one anchor field",
            ));
        }
        let (field, value) = &fields[0];
        let Value::I32(amount) = value else {
            return Err(TypeParseError::new(
                "vertical anchor",
                format!("field `{field}` must be an i32"),
            ));
        };
        match field.as_str() {
            "absolute" => Ok(Self::Absolute(*amount)),
            "above_bottom" => Ok(Self::AboveBottom(*amount)),
            "below_top" => Ok(Self::BelowTop(*amount)),
            "relative_to_sea_level" => Ok(Self::RelativeToSeaLevel(*amount)),
            _ => Err(TypeParseError::new(
                "vertical anchor",
                format!("unknown anchor field `{field}`"),
            )),
        }
    }

    pub const fn parts(self) -> (&'static str, i32) {
        match self {
            Self::Absolute(value) => ("absolute", value),
            Self::AboveBottom(value) => ("above_bottom", value),
            Self::BelowTop(value) => ("below_top", value),
            Self::RelativeToSeaLevel(value) => ("relative_to_sea_level", value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(name: &str) -> Value {
        Value::Map(vec![("type".to_owned(), Value::Str(name.to_owned()))])
    }

    #[test]
    fn registry_type_sets_match_the_26_3_codec_registries() {
        assert_eq!(PlacementType::ALL.len(), 18);
        assert_eq!(BlockPredicateType::ALL.len(), 16);
        assert_eq!(IntProviderType::ALL.len(), 8);
        assert_eq!(FloatProviderType::ALL.len(), 4);
        assert_eq!(HeightProviderType::ALL.len(), 6);
        assert_eq!(
            PlacementType::from_name("minecraft:random_chance"),
            Some(PlacementType::RandomChance)
        );
        assert_eq!(
            BlockPredicateType::from_name("minecraft:matching_biomes"),
            Some(BlockPredicateType::MatchingBiomes)
        );
    }

    #[test]
    fn strict_errors_name_the_family_and_unknown_type() {
        let error = decode_placement(&typed("minecraft:future_filter")).unwrap_err();
        assert_eq!(error.family, "placement");
        assert!(error.to_string().contains("minecraft:future_filter"));
    }

    #[test]
    fn lenient_unknown_type_keeps_its_name_and_original_tree() {
        let input = Value::Map(vec![
            ("type".to_owned(), Value::Str("minecraft:future_filter".to_owned())),
            ("distance".to_owned(), Value::F32(0.25)),
        ]);
        let decoded = decode_placement_lenient(&input).unwrap();
        assert_eq!(
            decoded.discriminator,
            Discriminator::Unsupported("minecraft:future_filter".to_owned())
        );
        assert_eq!(decoded.value, input);
    }

    #[test]
    fn malformed_or_missing_discriminator_is_not_leniently_accepted() {
        assert!(decode_placement_lenient(&Value::Null)
            .unwrap_err()
            .to_string()
            .contains("placement"));
        assert!(decode_block_predicate_lenient(&Value::Map(Vec::new()))
            .unwrap_err()
            .to_string()
            .contains("missing string `type`"));
        let malformed = Value::Map(vec![("type".to_owned(), Value::I32(1))]);
        assert!(decode_placement_lenient(&malformed)
            .unwrap_err()
            .to_string()
            .contains("must be a string"));
        let duplicate = Value::Map(vec![
            ("type".to_owned(), Value::Str("count".to_owned())),
            ("type".to_owned(), Value::Str("heightmap".to_owned())),
        ]);
        assert!(decode_placement_lenient(&duplicate)
            .unwrap_err()
            .to_string()
            .contains("duplicate"));
    }

    #[test]
    fn provider_families_resolve_overlapping_names_independently() {
        assert_eq!(
            decode_int_provider(&typed("uniform")).unwrap().discriminator,
            Discriminator::Known(IntProviderType::Uniform)
        );
        assert_eq!(
            decode_float_provider(&typed("uniform")).unwrap().discriminator,
            Discriminator::Known(FloatProviderType::Uniform)
        );
        assert_eq!(
            decode_height_provider(&typed("uniform")).unwrap().discriminator,
            Discriminator::Known(HeightProviderType::Uniform)
        );
        assert!(matches!(
            ProviderConfig::int(&Value::I32(3)).unwrap(),
            ProviderConfig::Int(_)
        ));
        assert!(matches!(
            ProviderConfig::float(&Value::F32(0.5)).unwrap(),
            ProviderConfig::Float(_)
        ));
        assert!(matches!(
            ProviderConfig::height(&typed("uniform")).unwrap(),
            ProviderConfig::Height(_)
        ));
        assert_eq!(
            ProviderConfig::int(&Value::I32(3)).unwrap().family(),
            "integer provider"
        );
        assert_eq!(
            decode_int_provider(&Value::I32(7)).unwrap().discriminator,
            Discriminator::Known(IntProviderType::Constant)
        );
        assert_eq!(
            decode_float_provider(&Value::F32(0.5)).unwrap().discriminator,
            Discriminator::Known(FloatProviderType::Constant)
        );
    }

    #[test]
    fn placement_config_exposes_stable_type_name() {
        let config = PlacementConfig::decode(&typed("minecraft:in_square")).unwrap();
        assert_eq!(config.type_name(), "in_square");
        // `count` requires its `count` field; an unlisted field is rejected for every type.
        assert!(PlacementConfig::decode(&typed("minecraft:count")).is_err());
        let mut with_extra = typed("minecraft:in_square");
        if let Value::Map(fields) = &mut with_extra {
            fields.push(("zzz".to_owned(), Value::Null));
        }
        assert!(PlacementConfig::decode(&with_extra).is_err());
    }

    #[test]
    fn strict_field_checker_names_unknown_fields() {
        let value = Value::Map(vec![
            ("type".into(), Value::Str("count".into())),
            ("count".into(), Value::I32(2)),
            ("future".into(), Value::Bool(true)),
        ]);
        let error = reject_unknown_fields(&value, "placement", &["type", "count"]).unwrap_err();
        assert!(error.to_string().contains("unknown field `future`"));
        assert!(reject_unknown_fields(&value, "placement", &["type", "count", "future"]).is_ok());
    }

    #[test]
    fn vertical_anchor_decodes_each_map_alternative() {
        for (field, expected) in [
            ("absolute", VerticalAnchor::Absolute(12)),
            ("above_bottom", VerticalAnchor::AboveBottom(12)),
            ("below_top", VerticalAnchor::BelowTop(12)),
            ("relative_to_sea_level", VerticalAnchor::RelativeToSeaLevel(12)),
        ] {
            let value = Value::Map(vec![(field.to_owned(), Value::I32(12))]);
            assert_eq!(VerticalAnchor::decode(&value).unwrap(), expected);
            assert_eq!(
                VerticalAnchor::decode(&Value::Map(vec![(
                    expected.parts().0.to_owned(),
                    Value::I32(expected.parts().1)
                )]))
                .unwrap(),
                expected
            );
        }
        assert!(VerticalAnchor::decode(&Value::I32(12)).is_err());
    }
}
