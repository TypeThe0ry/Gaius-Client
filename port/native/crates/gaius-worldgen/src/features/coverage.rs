//! Fail-closed FEATURES world coverage evaluation.
//!
//! `PARSE_SUPPORTED` documents the codec discriminator families admitted by
//! the current data model. `EXEC_SUPPORTED` lists the types whose execution exists (WP3: placement; the
//! later feature-execution work packages add their supported records.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::LazyLock;

use super::blocks::DecodeBudget;
use super::ir::IrError;
use super::value::StringTable;

/// Codec-family discriminator recorded by FMETA and used in stable verdicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum TypeKind {
    Feature = 0,
    Placement = 1,
    BlockPredicate = 2,
    Provider = 3,
    Placer = 4,
    Decorator = 5,
    Size = 6,
    Behavior = 7,
    RuleTest = 8,
}

impl TypeKind {
    pub fn from_wire(value: u8) -> Result<Self, IrError> {
        match value {
            0 => Ok(Self::Feature),
            1 => Ok(Self::Placement),
            2 => Ok(Self::BlockPredicate),
            3 => Ok(Self::Provider),
            4 => Ok(Self::Placer),
            5 => Ok(Self::Decorator),
            6 => Ok(Self::Size),
            7 => Ok(Self::Behavior),
            8 => Ok(Self::RuleTest),
            _ => Err(IrError::at(0, format!("unknown FMETA type kind {value}"))),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Feature => "feature",
            Self::Placement => "placement",
            Self::BlockPredicate => "predicate",
            Self::Provider => "provider",
            Self::Placer => "placer",
            Self::Decorator => "decorator",
            Self::Size => "size",
            Self::Behavior => "behavior",
            Self::RuleTest => "rule_test",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TypeRef {
    pub kind: TypeKind,
    pub name: String,
}

impl TypeRef {
    pub fn new(kind: TypeKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
        }
    }
}

pub const PARSE_SUPPORTED: &[&str] = &[
    "decorator:minecraft:alter_ground",
    "decorator:minecraft:attached_to_leaves",
    "decorator:minecraft:attached_to_logs",
    "decorator:minecraft:beehive",
    "decorator:minecraft:cocoa",
    "decorator:minecraft:creaking_heart",
    "decorator:minecraft:leave_vine",
    "decorator:minecraft:pale_moss",
    "decorator:minecraft:place_on_ground",
    "decorator:minecraft:shelf_mushroom",
    "decorator:minecraft:trunk_vine",
    "feature:minecraft:bamboo",
    "feature:minecraft:block_blob",
    "feature:minecraft:block_column",
    "feature:minecraft:block_pile",
    "feature:minecraft:blue_ice",
    "feature:minecraft:bonus_chest",
    "feature:minecraft:chorus_plant",
    "feature:minecraft:coral_claw",
    "feature:minecraft:coral_tree",
    "feature:minecraft:delta_feature",
    "feature:minecraft:disk",
    "feature:minecraft:end_gateway",
    "feature:minecraft:end_island",
    "feature:minecraft:end_platform",
    "feature:minecraft:end_podium",
    "feature:minecraft:end_spike",
    "feature:minecraft:fallen_tree",
    "feature:minecraft:fill_layer",
    "feature:minecraft:fossil",
    "feature:minecraft:freeze_top_layer",
    "feature:minecraft:geode",
    "feature:minecraft:huge_brown_mushroom",
    "feature:minecraft:huge_fungus",
    "feature:minecraft:huge_red_mushroom",
    "feature:minecraft:iceberg",
    "feature:minecraft:lake",
    "feature:minecraft:large_dripstone",
    "feature:minecraft:monster_room",
    "feature:minecraft:multiface_growth",
    "feature:minecraft:netherrack_replace_blobs",
    "feature:minecraft:no_op",
    "feature:minecraft:ore",
    "feature:minecraft:overlay",
    "feature:minecraft:projected_random_patchy_square",
    "feature:minecraft:random_boolean_selector",
    "feature:minecraft:random_neighbor_spread",
    "feature:minecraft:random_selector",
    "feature:minecraft:replace_single_block",
    "feature:minecraft:root_system",
    "feature:minecraft:scattered_ore",
    "feature:minecraft:sculk_patch",
    "feature:minecraft:sequence",
    "feature:minecraft:simple_block",
    "feature:minecraft:simple_random_selector",
    "feature:minecraft:single_block_pillar",
    "feature:minecraft:speleothem",
    "feature:minecraft:speleothem_cluster",
    "feature:minecraft:spike",
    "feature:minecraft:spring_feature",
    "feature:minecraft:stepped_column_cluster",
    "feature:minecraft:template",
    "feature:minecraft:tree",
    "feature:minecraft:underwater_magma",
    "feature:minecraft:vegetation_patch",
    "feature:minecraft:vines",
    "feature:minecraft:void_start_platform",
    "feature:minecraft:waterlogged_vegetation_patch",
    "feature:minecraft:weighted_random_selector",
    "placement:minecraft:biome",
    "placement:minecraft:block_predicate_filter",
    "placement:minecraft:count",
    "placement:minecraft:count_on_every_layer",
    "placement:minecraft:cuboid",
    "placement:minecraft:environment_scan",
    "placement:minecraft:fixed_placement",
    "placement:minecraft:height_range",
    "placement:minecraft:heightmap",
    "placement:minecraft:in_square",
    "placement:minecraft:noise_based_count",
    "placement:minecraft:noise_threshold_count",
    "placement:minecraft:offset",
    "placement:minecraft:random_chance",
    "placement:minecraft:randomly_selected",
    "placement:minecraft:rarity_filter",
    "placement:minecraft:surface_relative_threshold_filter",
    "placement:minecraft:surface_water_depth_filter",
    "placer:minecraft:acacia_foliage_placer",
    "placer:minecraft:bending_trunk_placer",
    "placer:minecraft:blob_foliage_placer",
    "placer:minecraft:bush_foliage_placer",
    "placer:minecraft:cherry_foliage_placer",
    "placer:minecraft:cherry_trunk_placer",
    "placer:minecraft:dark_oak_foliage_placer",
    "placer:minecraft:dark_oak_trunk_placer",
    "placer:minecraft:fancy_foliage_placer",
    "placer:minecraft:fancy_trunk_placer",
    "placer:minecraft:forking_trunk_placer",
    "placer:minecraft:giant_trunk_placer",
    "placer:minecraft:jungle_foliage_placer",
    "placer:minecraft:mangrove_root_placer",
    "placer:minecraft:mega_jungle_trunk_placer",
    "placer:minecraft:mega_pine_foliage_placer",
    "placer:minecraft:pine_foliage_placer",
    "placer:minecraft:poplar_foliage_placer",
    "placer:minecraft:poplar_trunk_placer",
    "placer:minecraft:random_spread_foliage_placer",
    "placer:minecraft:spruce_foliage_placer",
    "placer:minecraft:straight_trunk_placer",
    "placer:minecraft:upwards_branching_trunk_placer",
    "predicate:minecraft:all_of",
    "predicate:minecraft:any_of",
    "predicate:minecraft:has_sturdy_face",
    "predicate:minecraft:height_range",
    "predicate:minecraft:inside_world_bounds",
    "predicate:minecraft:matching_biomes",
    "predicate:minecraft:matching_block_tag",
    "predicate:minecraft:matching_blocks",
    "predicate:minecraft:matching_fluids",
    "predicate:minecraft:not",
    "predicate:minecraft:replaceable",
    "predicate:minecraft:solid",
    "predicate:minecraft:true",
    "predicate:minecraft:unobstructed",
    "predicate:minecraft:volume_match",
    "predicate:minecraft:would_survive",
    "provider:minecraft:biased_to_bottom",
    "provider:minecraft:clamped",
    "provider:minecraft:clamped_normal",
    "provider:minecraft:constant",
    "provider:minecraft:copy_properties",
    "provider:minecraft:dual_noise",
    "provider:minecraft:noise",
    "provider:minecraft:noise_threshold",
    "provider:minecraft:random_block",
    "provider:minecraft:randomized_int",
    "provider:minecraft:rotated",
    "provider:minecraft:rule_based",
    "provider:minecraft:simple",
    "provider:minecraft:trapezoid",
    "provider:minecraft:uniform",
    "provider:minecraft:very_biased_to_bottom",
    "provider:minecraft:weighted",
    "provider:minecraft:weighted_list",
    "rule_test:minecraft:all_of",
    "rule_test:minecraft:any_of",
    "rule_test:minecraft:height_match",
    "rule_test:minecraft:not",
    "rule_test:minecraft:tag_match",
    "size:minecraft:three_layers_feature_size",
    "size:minecraft:two_layers_feature_size",
];

/// Placement-stage execution implemented by WP3 and checked against the JVM probe (`golden/features/wp3`): every
/// placement modifier, block predicate and value provider the overworld closure uses. (`randomly_selected`, `true`,
/// `inside_world_bounds` and `volume_match` are implemented but absent from the real image, so they carry no
/// differential evidence and are not registered.) Feature bodies are appended by WP4..WP6.
pub const EXEC_SUPPORTED_WP3: &[(TypeKind, &str)] = &[
    (TypeKind::Placement, "minecraft:biome"),
    (TypeKind::Placement, "minecraft:block_predicate_filter"),
    (TypeKind::Placement, "minecraft:count"),
    (TypeKind::Placement, "minecraft:cuboid"),
    (TypeKind::Placement, "minecraft:environment_scan"),
    (TypeKind::Placement, "minecraft:height_range"),
    (TypeKind::Placement, "minecraft:heightmap"),
    (TypeKind::Placement, "minecraft:in_square"),
    (TypeKind::Placement, "minecraft:noise_based_count"),
    (TypeKind::Placement, "minecraft:noise_threshold_count"),
    (TypeKind::Placement, "minecraft:offset"),
    (TypeKind::Placement, "minecraft:random_chance"),
    (TypeKind::Placement, "minecraft:rarity_filter"),
    (TypeKind::Placement, "minecraft:surface_relative_threshold_filter"),
    (TypeKind::Placement, "minecraft:surface_water_depth_filter"),
    (TypeKind::BlockPredicate, "minecraft:all_of"),
    (TypeKind::BlockPredicate, "minecraft:any_of"),
    (TypeKind::BlockPredicate, "minecraft:has_sturdy_face"),
    (TypeKind::BlockPredicate, "minecraft:matching_block_tag"),
    (TypeKind::BlockPredicate, "minecraft:matching_blocks"),
    (TypeKind::BlockPredicate, "minecraft:matching_fluids"),
    (TypeKind::BlockPredicate, "minecraft:not"),
    (TypeKind::BlockPredicate, "minecraft:replaceable"),
    (TypeKind::BlockPredicate, "minecraft:solid"),
    (TypeKind::BlockPredicate, "minecraft:would_survive"),
    // canSurvive of the block classes behind the would_survive predicates (updateShape is WP4..WP6 write-path scope)
    (TypeKind::Behavior, "CactusBlock"),
    (TypeKind::Behavior, "FireflyBushBlock"),
    (TypeKind::Behavior, "MangrovePropaguleBlock"),
    (TypeKind::Behavior, "SaplingBlock"),
    (TypeKind::Behavior, "SugarCaneBlock"),
    (TypeKind::RuleTest, "minecraft:all_of"),
    (TypeKind::RuleTest, "minecraft:any_of"),
    (TypeKind::RuleTest, "minecraft:height_match"),
    (TypeKind::RuleTest, "minecraft:not"),
    (TypeKind::RuleTest, "minecraft:tag_match"),
    (TypeKind::Provider, "minecraft:biased_to_bottom"),
    (TypeKind::Provider, "minecraft:clamped"),
    (TypeKind::Provider, "minecraft:clamped_normal"),
    (TypeKind::Provider, "minecraft:trapezoid"),
    (TypeKind::Provider, "minecraft:uniform"),
    (TypeKind::Provider, "minecraft:very_biased_to_bottom"),
    (TypeKind::Provider, "minecraft:weighted_list"),
];

/// Feature bodies of the WP4 starter slice (`exec::feature`, `exec::ore`, `exec::disk`, `exec::spring`), checked against
/// the same-order oracle with a skip list (`golden/features/wp4`, `scripts/features-exec`): ore (24 configured features of
/// the overworld), disk (4), spring_feature (3), plus `scattered_ore` (no overworld data, unit tests and the shared
/// `canPlaceOre`) and the `rule_based` block state provider the sand and grass disks use.
pub const EXEC_SUPPORTED_WP4: &[(TypeKind, &str)] = &[
    (TypeKind::Feature, "minecraft:disk"),
    (TypeKind::Feature, "minecraft:ore"),
    (TypeKind::Feature, "minecraft:scattered_ore"),
    (TypeKind::Feature, "minecraft:spring_feature"),
    (TypeKind::Provider, "minecraft:rule_based"),
];

/// Feature bodies of the sculk package (WP6S): `exec::sculk`, checked against the same-order oracle with a skip list
/// (`golden/features/wp6s`). `sequence`, `overlay` and `simple_block` are NOT listed: exec only runs the narrow forms the
/// sculk data uses (`sculk_patch` inside them), the general types belong to the vegetation package.
pub const EXEC_SUPPORTED_WP6S: &[(TypeKind, &str)] = &[(TypeKind::Feature, "minecraft:sculk_patch")];

/// Tree package (WP5): `exec::trees` and `exec::tree::*`, checked against the vanilla classes (`golden/features/wp5`: the
/// same-order oracle with the selector shim, and the synthetic JVM cases with random configurations). `pale_moss` is NOT
/// listed (it places the configured feature `pale_moss_patch`, a `vegetation_patch`); `MushroomBlock` is NOT listed (its
/// `canSurvive` reads the real light engine, a job over a small mushroom on a lit block declines). The leaf classes
/// (`LeavesBlock` and its three subclasses) are handled by the `distance` property and the `leaves` tag.
pub const EXEC_SUPPORTED_WP5: &[(TypeKind, &str)] = &[
    (TypeKind::Feature, "minecraft:fallen_tree"),
    (TypeKind::Feature, "minecraft:huge_brown_mushroom"),
    (TypeKind::Feature, "minecraft:huge_red_mushroom"),
    (TypeKind::Feature, "minecraft:tree"),
    (TypeKind::Placer, "minecraft:acacia_foliage_placer"),
    (TypeKind::Placer, "minecraft:bending_trunk_placer"),
    (TypeKind::Placer, "minecraft:blob_foliage_placer"),
    (TypeKind::Placer, "minecraft:bush_foliage_placer"),
    (TypeKind::Placer, "minecraft:cherry_foliage_placer"),
    (TypeKind::Placer, "minecraft:cherry_trunk_placer"),
    (TypeKind::Placer, "minecraft:dark_oak_foliage_placer"),
    (TypeKind::Placer, "minecraft:dark_oak_trunk_placer"),
    (TypeKind::Placer, "minecraft:fancy_foliage_placer"),
    (TypeKind::Placer, "minecraft:fancy_trunk_placer"),
    (TypeKind::Placer, "minecraft:forking_trunk_placer"),
    (TypeKind::Placer, "minecraft:giant_trunk_placer"),
    (TypeKind::Placer, "minecraft:jungle_foliage_placer"),
    (TypeKind::Placer, "minecraft:mangrove_root_placer"),
    (TypeKind::Placer, "minecraft:mega_jungle_trunk_placer"),
    (TypeKind::Placer, "minecraft:mega_pine_foliage_placer"),
    (TypeKind::Placer, "minecraft:pine_foliage_placer"),
    (TypeKind::Placer, "minecraft:poplar_foliage_placer"),
    (TypeKind::Placer, "minecraft:poplar_trunk_placer"),
    (TypeKind::Placer, "minecraft:random_spread_foliage_placer"),
    (TypeKind::Placer, "minecraft:spruce_foliage_placer"),
    (TypeKind::Placer, "minecraft:straight_trunk_placer"),
    (TypeKind::Placer, "minecraft:upwards_branching_trunk_placer"),
    (TypeKind::Decorator, "minecraft:alter_ground"),
    (TypeKind::Decorator, "minecraft:attached_to_leaves"),
    (TypeKind::Decorator, "minecraft:attached_to_logs"),
    (TypeKind::Decorator, "minecraft:beehive"),
    (TypeKind::Decorator, "minecraft:cocoa"),
    (TypeKind::Decorator, "minecraft:creaking_heart"),
    (TypeKind::Decorator, "minecraft:leave_vine"),
    (TypeKind::Decorator, "minecraft:place_on_ground"),
    (TypeKind::Decorator, "minecraft:shelf_mushroom"),
    (TypeKind::Decorator, "minecraft:trunk_vine"),
    (TypeKind::Size, "minecraft:three_layers_feature_size"),
    (TypeKind::Size, "minecraft:two_layers_feature_size"),
    (TypeKind::Provider, "minecraft:randomized_int"),
    (TypeKind::Provider, "minecraft:simple"),
    (TypeKind::Provider, "minecraft:weighted"),
    // updateShape of the block classes along the faces of a placed tree (`exec::tree::update`)
    (TypeKind::Behavior, "CarpetBlock"),
    (TypeKind::Behavior, "ColoredFallingBlock"),
    (TypeKind::Behavior, "FlowerBedBlock"),
    (TypeKind::Behavior, "FlowerBlock"),
    (TypeKind::Behavior, "GrassBlock"),
    (TypeKind::Behavior, "HugeMushroomBlock"),
    (TypeKind::Behavior, "LeafLitterBlock"),
    (TypeKind::Behavior, "LeavesBlock"),
    (TypeKind::Behavior, "LiquidBlock"),
    (TypeKind::Behavior, "MangroveLeavesBlock"),
    (TypeKind::Behavior, "MangroveRootsBlock"),
    (TypeKind::Behavior, "SandBlock"),
    (TypeKind::Behavior, "SnowyBlock"),
    (TypeKind::Behavior, "TallGrassBlock"),
    (TypeKind::Behavior, "TintedParticleLeavesBlock"),
    (TypeKind::Behavior, "UntintedParticleLeavesBlock"),
];

/// The registry of executable types (each work package appends its own constant above and extends this list).
/// A type is a `TypeRef` that owns its name, so the registry is built once.
pub static EXEC_SUPPORTED: LazyLock<Vec<TypeRef>> = LazyLock::new(|| {
    EXEC_SUPPORTED_WP3
        .iter()
        .chain(EXEC_SUPPORTED_WP4)
        .chain(EXEC_SUPPORTED_WP6S)
        .chain(EXEC_SUPPORTED_WP5)
        .map(|(kind, name)| TypeRef::new(*kind, *name))
        .collect()
});

/// Whether execution of the type is implemented (fail-closed: unknown means no).
pub fn is_execution_supported(kind: TypeKind, name: &str) -> bool {
    EXEC_SUPPORTED.iter().any(|t| t.kind == kind && t.name == name)
}

pub fn is_parse_supported(kind: TypeKind, name: &str) -> bool {
    if kind == TypeKind::Behavior {
        // Behaviour classes are data rows, not codec discriminators; the exec list decides about them.
        return true;
    }
    let key = format!("{}:{name}", kind.as_str());
    PARSE_SUPPORTED.binary_search(&key.as_str()).is_ok()
}

/// Returns typed codec discriminators advertised by the Rust parse model.
pub fn parse_supported_types() -> Vec<TypeRef> {
    PARSE_SUPPORTED
        .iter()
        .filter_map(|entry| {
            let (kind, name) = entry.split_once(':')?;
            let (namespace, path) = name.split_once(':')?;
            let kind = match kind {
                "feature" => TypeKind::Feature,
                "placement" => TypeKind::Placement,
                "predicate" => TypeKind::BlockPredicate,
                "provider" => TypeKind::Provider,
                "placer" => TypeKind::Placer,
                "decorator" => TypeKind::Decorator,
                "size" => TypeKind::Size,
                "rule_test" => TypeKind::RuleTest,
                _ => return None,
            };
            Some(TypeRef::new(kind, format!("{namespace}:{path}")))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimensionKind {
    Overworld,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeneratorKind {
    NoiseBased,
    Other,
}

#[derive(Clone, Debug)]
pub struct CoverageInput<'a> {
    pub dimension: DimensionKind,
    pub generator: GeneratorKind,
    pub state_count: usize,
    pub reachable_types: &'a [TypeRef],
    pub unbound_tags: &'a [String],
    pub sequence_matches: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverageVerdict {
    pub supported: bool,
    pub reasons: Vec<String>,
}

impl fmt::Display for CoverageVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.supported {
            f.write_str("OK")
        } else {
            f.write_str(&self.reasons.join(","))
        }
    }
}

/// Returns a deterministic, fail-closed verdict from live-world facts and
/// the feature execution registry reported by the loaded Rust module.
pub fn assess(input: &CoverageInput<'_>, exec_supported: &[TypeRef]) -> CoverageVerdict {
    if input.dimension != DimensionKind::Overworld {
        return CoverageVerdict {
            supported: false,
            reasons: vec!["NOT_OVERWORLD".into()],
        };
    }
    if input.generator != GeneratorKind::NoiseBased {
        return CoverageVerdict {
            supported: false,
            reasons: vec!["GENERATOR_NOT_NOISE_BASED".into()],
        };
    }
    let mut reasons = Vec::new();
    if input.state_count > 65_535 {
        reasons.push("STATE_COUNT_OVER_65535".into());
    }
    let supported: BTreeSet<&TypeRef> = exec_supported.iter().collect();
    for kind in &input.reachable_types.iter().collect::<BTreeSet<_>>() {
        if !supported.contains(kind) {
            reasons.push(format!("UNKNOWN_TYPE:{}:{}", kind.kind.as_str(), kind.name));
        }
    }
    let mut unbound: BTreeSet<&str> = input.unbound_tags.iter().map(String::as_str).collect();
    for tag in std::mem::take(&mut unbound) {
        reasons.push(format!("UNBOUND_TAG:{tag}"));
    }
    if !input.sequence_matches {
        reasons.push("SEQUENCE_MISMATCH".into());
    }
    CoverageVerdict {
        supported: reasons.is_empty(),
        reasons,
    }
}

/// One block class record of the `FMET` behaviour table (one row per block class simple name in the live
/// block registry, sorted by the name's UTF-8 bytes; `FBLK` block rows name their class the same way).
///
/// Wire layout of a row: `name: u32` (STRS index), `flags: u8`. Flag bits:
/// - [`BehaviorClass::CAN_SURVIVE`]: a class between this one and the block base class declares `canSurvive`,
///   so `BlockState.canSurvive` can differ from the base answer (always true) for blocks of this class;
/// - [`BehaviorClass::UPDATE_SHAPE`]: the class declares `updateShape` (neighbour shape updates can change or
///   remove the block);
/// - [`BehaviorClass::UNKNOWN`]: the class is absent from the committed bytecode-scan table; treated as
///   overriding both;
/// - [`BehaviorClass::USED`]: a block of this class is named by the baked feature programs.
///
/// A class is part of the world's closure types (as `TypeKind::Behavior`) when it overrides something and is
/// used; the execution package must list it in its exec support set or the world declines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BehaviorClass {
    pub name: String,
    pub flags: u8,
}

impl BehaviorClass {
    pub const CAN_SURVIVE: u8 = 1;
    pub const UPDATE_SHAPE: u8 = 2;
    pub const UNKNOWN: u8 = 4;
    pub const USED: u8 = 8;
    const ALL_FLAGS: u8 = 0xf;

    pub fn overrides_can_survive(&self) -> bool {
        self.flags & (Self::CAN_SURVIVE | Self::UNKNOWN) != 0
    }
    pub fn overrides_update_shape(&self) -> bool {
        self.flags & (Self::UPDATE_SHAPE | Self::UNKNOWN) != 0
    }
    /// True when survival or shape updates can differ from the base class behaviour.
    pub fn overrides(&self) -> bool {
        self.flags & (Self::CAN_SURVIVE | Self::UPDATE_SHAPE | Self::UNKNOWN) != 0
    }
    pub fn is_used(&self) -> bool {
        self.flags & Self::USED != 0
    }
    /// True when the class belongs to the coverage closure (`overrides() && is_used()`).
    pub fn closure_relevant(&self) -> bool {
        self.overrides() && self.is_used()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureMetadata {
    pub from_step: u32,
    pub placed_count: u32,
    pub configured_count: u32,
    pub biome_count: u32,
    pub state_count: u32,
    pub tag_count: u32,
    pub closure_types: Vec<TypeRef>,
    pub behavior_classes: Vec<BehaviorClass>,
    pub content_sha256: [u8; 32],
}

impl FeatureMetadata {
    /// Looks up the behaviour row of a block class simple name (rows are sorted, binary search).
    pub fn behavior_of(&self, class_name: &str) -> Option<&BehaviorClass> {
        self.behavior_classes
            .binary_search_by(|row| row.name.as_bytes().cmp(class_name.as_bytes()))
            .ok()
            .map(|index| &self.behavior_classes[index])
    }

    /// The `TypeKind::Behavior` closure entries implied by the behaviour rows, in sorted order.
    pub fn behavior_types(&self) -> Vec<TypeRef> {
        self.behavior_classes
            .iter()
            .filter(|row| row.closure_relevant())
            .map(|row| TypeRef::new(TypeKind::Behavior, row.name.clone()))
            .collect()
    }

    /// Decodes the `FMETA` section body (`FMET` on wire).
    pub fn decode(bytes: &[u8], strings: &StringTable) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        Self::decode_with_budget(bytes, strings, &mut budget)
    }

    /// Decodes `FMETA` using a budget shared with the other IR sections.
    pub fn decode_with_budget(bytes: &[u8], strings: &StringTable, budget: &mut DecodeBudget) -> Result<Self, IrError> {
        let mut reader = Reader::new(bytes, budget);
        let from_step = reader.u32()?;
        let placed_count = reader.u32()?;
        let configured_count = reader.u32()?;
        let biome_count = reader.u32()?;
        let state_count = reader.u32()?;
        let tag_count = reader.u32()?;
        let type_count = reader.count(5, "closure type count", 1 << 16)?;
        reader.reserve::<TypeRef>(type_count, "closure type rows")?;
        let mut closure_types = Vec::with_capacity(type_count);
        for _ in 0..type_count {
            let kind = TypeKind::from_wire(reader.u8()?)?;
            let name = reader.string(strings, "closure type")?;
            closure_types.push(TypeRef { kind, name });
        }
        if closure_types.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(reader.error("FMETA closure types are not strictly sorted"));
        }
        let behavior_count = reader.count(5, "behavior class count", 1 << 16)?;
        reader.reserve::<BehaviorClass>(behavior_count, "behavior class rows")?;
        let mut behavior_classes = Vec::with_capacity(behavior_count);
        for _ in 0..behavior_count {
            let name = reader.string(strings, "behavior class")?;
            let flags = reader.u8()?;
            if flags & !BehaviorClass::ALL_FLAGS != 0 {
                return Err(reader.error("FMETA behavior flags use reserved bits"));
            }
            behavior_classes.push(BehaviorClass { name, flags });
        }
        if behavior_classes
            .windows(2)
            .any(|pair| pair[0].name.as_bytes() >= pair[1].name.as_bytes())
        {
            return Err(reader.error("FMETA behavior classes are not strictly sorted"));
        }
        let content_sha256: [u8; 32] = reader
            .take(32)?
            .try_into()
            .map_err(|_| reader.error("invalid FMETA digest width"))?;
        reader.finish("FMETA")?;
        Ok(Self {
            from_step,
            placed_count,
            configured_count,
            biome_count,
            state_count,
            tag_count,
            closure_types,
            behavior_classes,
            content_sha256,
        })
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    budget: &'a mut DecodeBudget,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], budget: &'a mut DecodeBudget) -> Self {
        Self {
            bytes,
            offset: 0,
            budget,
        }
    }
    fn take(&mut self, count: usize) -> Result<&'a [u8], IrError> {
        let end = self
            .offset
            .checked_add(count)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| self.error("truncated FMETA section"))?;
        let value = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(value)
    }
    fn u8(&mut self) -> Result<u8, IrError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, IrError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn count(&mut self, minimum: usize, what: &str, maximum: usize) -> Result<usize, IrError> {
        let count = self.u32()? as usize;
        if count > maximum || count.saturating_mul(minimum.max(1)) > self.remaining() {
            return Err(self.error(&format!("{what} exceeds section bounds")));
        }
        Ok(count)
    }
    fn string(&mut self, strings: &StringTable, what: &str) -> Result<String, IrError> {
        let index = self.u32()?;
        let value = strings
            .get(index)
            .ok_or_else(|| self.error(&format!("{what} STR index out of range")))?;
        self.budget.charge(value.len(), what)?;
        Ok(value.to_owned())
    }
    fn reserve<T>(&mut self, count: usize, what: &str) -> Result<(), IrError> {
        self.budget.charge_items::<T>(count, what)
    }
    fn remaining(&self) -> usize {
        self.bytes.len() - self.offset
    }
    fn finish(&self, what: &str) -> Result<(), IrError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(self.error(&format!("trailing bytes in {what}")))
        }
    }
    fn error(&self, message: &str) -> IrError {
        IrError::at(self.offset, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execution_support_query_is_fail_closed() {
        assert!(is_execution_supported(TypeKind::Placement, "minecraft:count"));
        assert!(!is_execution_supported(TypeKind::Placement, "minecraft:unknown"));
        assert!(!is_execution_supported(TypeKind::Feature, "minecraft:count"));
    }

    #[test]
    fn wp3_registry_lists_only_parseable_overworld_closure_types() {
        assert_eq!(
            EXEC_SUPPORTED.len(),
            EXEC_SUPPORTED_WP3.len() + EXEC_SUPPORTED_WP4.len() + EXEC_SUPPORTED_WP6S.len() + EXEC_SUPPORTED_WP5.len()
        );
        for t in EXEC_SUPPORTED.iter() {
            assert!(is_parse_supported(t.kind, &t.name), "{t:?} must also parse");
        }
        assert!(is_execution_supported(
            TypeKind::BlockPredicate,
            "minecraft:would_survive"
        ));
        assert!(!is_execution_supported(
            TypeKind::Placement,
            "minecraft:count_on_every_layer"
        ));
        assert!(!is_execution_supported(
            TypeKind::Placement,
            "minecraft:fixed_placement"
        ));
        // feature bodies exist for the WP4 slice (ore-class features) and the WP5 trees; vegetation is a later package
        assert!(is_execution_supported(TypeKind::Feature, "minecraft:ore"));
        assert!(is_execution_supported(TypeKind::Feature, "minecraft:tree"));
        assert!(!is_execution_supported(TypeKind::Decorator, "minecraft:pale_moss"));
        assert!(!is_execution_supported(TypeKind::Feature, "minecraft:vegetation_patch"));
    }

    #[test]
    fn execution_registry_empty_declines_and_reports_sorted_types() {
        let types = [
            TypeRef::new(TypeKind::Feature, "minecraft:ore"),
            TypeRef::new(TypeKind::Feature, "minecraft:tree"),
        ];
        let input = CoverageInput {
            dimension: DimensionKind::Overworld,
            generator: GeneratorKind::NoiseBased,
            state_count: 40_000,
            reachable_types: &types,
            unbound_tags: &[],
            sequence_matches: true,
        };
        let verdict = assess(&input, &[]);
        assert!(!verdict.supported);
        assert_eq!(
            verdict.reasons,
            vec![
                "UNKNOWN_TYPE:feature:minecraft:ore",
                "UNKNOWN_TYPE:feature:minecraft:tree"
            ]
        );
    }

    #[test]
    fn execution_registry_matching_parse_registry_accepts_its_closure() {
        let types = parse_supported_types();
        let input = CoverageInput {
            dimension: DimensionKind::Overworld,
            generator: GeneratorKind::NoiseBased,
            state_count: 40_000,
            reachable_types: &types,
            unbound_tags: &[],
            sequence_matches: true,
        };
        let verdict = assess(&input, &types);
        assert!(verdict.supported);
        assert_eq!(verdict.to_string(), "OK");

        let mut without_ore = types.clone();
        without_ore.retain(|entry| entry != &TypeRef::new(TypeKind::Feature, "minecraft:ore"));
        let verdict = assess(&input, &without_ore);
        assert!(!verdict.supported);
        assert_eq!(verdict.reasons, ["UNKNOWN_TYPE:feature:minecraft:ore"]);
    }

    #[test]
    fn unknown_type_uses_a_valid_kind_and_a_name_outside_the_parse_registry() {
        let unknown = TypeRef::new(TypeKind::Feature, "minecraft:future_feature");
        assert!(!is_parse_supported(unknown.kind, &unknown.name));
        let input = CoverageInput {
            dimension: DimensionKind::Overworld,
            generator: GeneratorKind::NoiseBased,
            state_count: 1,
            reachable_types: std::slice::from_ref(&unknown),
            unbound_tags: &[],
            sequence_matches: true,
        };
        assert_eq!(
            assess(&input, &[]).reasons,
            ["UNKNOWN_TYPE:feature:minecraft:future_feature"]
        );
        assert!(TypeKind::from_wire(u8::MAX).is_err());
    }

    #[test]
    fn parse_registry_is_sorted_and_includes_all_codec_families() {
        assert!(PARSE_SUPPORTED.windows(2).all(|pair| pair[0] < pair[1]));
        for (kind, name) in [
            (TypeKind::Feature, "minecraft:ore"),
            (TypeKind::Placement, "minecraft:count"),
            (TypeKind::BlockPredicate, "minecraft:matching_blocks"),
            (TypeKind::Provider, "minecraft:uniform"),
            (TypeKind::Provider, "minecraft:simple"),
            (TypeKind::Placer, "minecraft:straight_trunk_placer"),
            (TypeKind::Decorator, "minecraft:beehive"),
            (TypeKind::Size, "minecraft:two_layers_feature_size"),
        ] {
            assert!(is_parse_supported(kind, name), "{kind:?}:{name}");
        }
        assert!(parse_supported_types().contains(&TypeRef::new(TypeKind::Size, "minecraft:two_layers_feature_size")));
        assert!(!is_parse_supported(TypeKind::Feature, "minecraft:bogus"));
    }

    #[test]
    fn parse_registry_covers_every_declared_discriminator() {
        use super::super::program::features::{
            BlockStateProviderType, FeatureSizeType, FeatureType, FoliagePlacerType, RootPlacerType, TreeDecoratorType,
            TrunkPlacerType,
        };
        use super::super::program::types::{
            BlockPredicateType, FloatProviderType, HeightProviderType, IntProviderType, PlacementType,
        };

        macro_rules! assert_family {
            ($kind:expr, $types:ty) => {
                for value in <$types>::ALL {
                    assert!(
                        is_parse_supported($kind, &format!("minecraft:{}", value.name())),
                        "{}:{}",
                        $kind.as_str(),
                        value.name()
                    );
                }
            };
        }

        assert_family!(TypeKind::Feature, FeatureType);
        assert_family!(TypeKind::Placement, PlacementType);
        assert_family!(TypeKind::BlockPredicate, BlockPredicateType);
        assert_family!(TypeKind::Provider, IntProviderType);
        assert_family!(TypeKind::Provider, FloatProviderType);
        assert_family!(TypeKind::Provider, HeightProviderType);
        assert_family!(TypeKind::Provider, BlockStateProviderType);
        assert_family!(TypeKind::Placer, TrunkPlacerType);
        assert_family!(TypeKind::Placer, FoliagePlacerType);
        assert_family!(TypeKind::Placer, RootPlacerType);
        assert_family!(TypeKind::Decorator, TreeDecoratorType);
        assert_family!(TypeKind::Size, FeatureSizeType);
    }

    #[test]
    fn checks_world_gates_and_missing_tags() {
        let input = CoverageInput {
            dimension: DimensionKind::Other,
            generator: GeneratorKind::Other,
            state_count: 70_000,
            reachable_types: &[],
            unbound_tags: &["minecraft:leaves".into()],
            sequence_matches: false,
        };
        assert_eq!(assess(&input, &[]).reasons, ["NOT_OVERWORLD"]);
        let mut input = input;
        input.dimension = DimensionKind::Overworld;
        assert_eq!(assess(&input, &[]).reasons, ["GENERATOR_NOT_NOISE_BASED"]);
        input.generator = GeneratorKind::NoiseBased;
        assert_eq!(
            assess(&input, &[]).reasons,
            [
                "STATE_COUNT_OVER_65535",
                "UNBOUND_TAG:minecraft:leaves",
                "SEQUENCE_MISMATCH"
            ]
        );
    }

    #[test]
    fn metadata_decoder_charges_shared_allocation_budget() {
        let strings = StringTable::new(["minecraft:ore".to_owned()]);
        let mut bytes = Vec::new();
        for value in [6u32, 1, 1, 1, 1, 1, 1] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.push(TypeKind::Feature as u8);
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 32]);

        let mut budget = DecodeBudget::new(1);
        assert!(FeatureMetadata::decode_with_budget(&bytes, &strings, &mut budget).is_err());
    }
}
