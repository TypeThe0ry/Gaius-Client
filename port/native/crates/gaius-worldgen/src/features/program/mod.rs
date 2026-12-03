//! Typed envelope for placed and configured feature value trees.
//!
//! Values remain structurally typed (`I32`/`F32`/etc.) until feature-specific
//! execution modules consume them. This module owns record identity and
//! registry closure validation; it never executes a feature.

pub mod features;
pub mod schema;
mod schema_data;
pub mod types;

use std::collections::BTreeSet;

use self::schema::{validate_program, SchemaError, Validation};
use self::types::{PlacementType, TypedValue};
use super::blocks::DecodeBudget;
use super::coverage::{TypeKind, TypeRef};
use super::ir::IrError;
use super::value::{StringTable, Value};

pub const MAX_PROGRAMS: usize = 1 << 18;
pub const PLACED: u8 = 0;
pub const CONFIGURED: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    Placed,
    Configured,
}

/// Reference from a placed feature root to its configured feature.
#[derive(Clone, Debug, PartialEq)]
pub enum FeatureRef {
    /// Registry name of a configured program in the same image.
    Named(String),
    /// Inline configured feature value (a typed `Feature` tree, already schema-validated).
    Inline(Value),
}

/// A placed feature root: `{feature, placement[]}`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedRoot {
    pub feature: FeatureRef,
    /// Placement modifiers in order, each with its decoded discriminator and the original tree.
    pub placement: Vec<TypedValue<PlacementType>>,
}

/// Root program view dispatched on the record kind: a placed root, or a configured feature tree.
#[derive(Clone, Debug, PartialEq)]
pub enum TypedProgram {
    Placed(PlacedRoot),
    Configured(TypedValue<self::features::FeatureType>),
}

impl ProgramKind {
    fn from_wire(value: u8) -> Result<Self, IrError> {
        match value {
            PLACED => Ok(Self::Placed),
            CONFIGURED => Ok(Self::Configured),
            _ => Err(IrError::at(0, format!("unknown FPRG record kind {value}"))),
        }
    }
    pub const fn to_wire(self) -> u8 {
        match self {
            Self::Placed => PLACED,
            Self::Configured => CONFIGURED,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProgramNode {
    pub kind: ProgramKind,
    /// `None` identifies a direct (unnamed) holder value.
    pub name: Option<String>,
    /// Full vanilla-codec value tree. It preserves every scalar width.
    pub value: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProgramTable {
    pub nodes: Vec<ProgramNode>,
}

impl ProgramTable {
    /// Decodes `FPRG`: count, then kind byte, optional name index, and one
    /// prefix-encoded value tree per row.
    pub fn decode(bytes: &[u8], strings: &StringTable) -> Result<Self, IrError> {
        let mut budget = DecodeBudget::default();
        Self::decode_with_budget(bytes, strings, &mut budget)
    }

    /// Decodes `FPRG` using the allocation budget shared by the full image.
    pub fn decode_with_budget(bytes: &[u8], strings: &StringTable, budget: &mut DecodeBudget) -> Result<Self, IrError> {
        let mut reader = Reader::new(bytes);
        let count = reader.count(5, "program count", MAX_PROGRAMS)?;
        budget.charge_items::<ProgramNode>(count, "FPRG program records")?;
        budget.charge_items::<[usize; 4]>(count, "FPRG name index set")?;
        let mut nodes = Vec::with_capacity(count);
        let mut named = BTreeSet::new();
        for _ in 0..count {
            let kind = ProgramKind::from_wire(reader.u8()?)?;
            let name_index = reader.u32()?;
            let name = if name_index == u32::MAX {
                None
            } else {
                let value = strings
                    .get(name_index)
                    .ok_or_else(|| reader.error("program name STR index out of range"))?;
                budget.charge(
                    value.len().saturating_add(core::mem::size_of::<String>()),
                    "FPRG program names",
                )?;
                Some(value.to_owned())
            };
            if let Some(index) = (name_index != u32::MAX).then_some(name_index) {
                if !named.insert((kind.to_wire(), index)) {
                    return Err(reader.error("duplicate named program"));
                }
            }
            let remaining_budget = budget.limit().saturating_sub(budget.used());
            let (value, consumed, value_allocation) =
                Value::decode_prefix_with_limit(reader.remaining_bytes(), strings, remaining_budget)?;
            budget.charge(value_allocation, "FPRG program values")?;
            reader.advance(consumed)?;
            nodes.push(ProgramNode { kind, name, value });
        }
        reader.finish("FPRG")?;
        Ok(Self { nodes })
    }

    pub fn encode(&self, strings: &StringTable) -> Result<Vec<u8>, IrError> {
        if self.nodes.len() > MAX_PROGRAMS {
            return Err(IrError::at(0, "program count exceeds limit"));
        }
        let mut writer = Writer::default();
        writer.u32(self.nodes.len() as u32);
        let mut named = BTreeSet::new();
        for node in &self.nodes {
            writer.u8(node.kind.to_wire());
            match &node.name {
                None => writer.u32(u32::MAX),
                Some(name) => {
                    let index = strings
                        .index_of(name)
                        .ok_or_else(|| IrError::at(writer.bytes.len(), "program name missing from STRS"))?;
                    if !named.insert((node.kind.to_wire(), index)) {
                        return Err(IrError::at(writer.bytes.len(), "duplicate named program"));
                    }
                    writer.u32(index);
                }
            }
            let encoded = node.value.encode(strings)?;
            writer.bytes.extend_from_slice(&encoded);
        }
        Ok(writer.bytes)
    }

    /// Validates every program tree against the per-type schemas, dispatching on the record kind (a placed
    /// root is `{feature, placement[]}`, a configured root is a typed feature node). Unknown type names are
    /// collected in `unsupported` (so coverage can name them); unknown fields and missing required fields of
    /// known types are errors that carry the record index and the field path.
    pub fn validate(&self) -> Result<Validation, SchemaError> {
        let mut total = Validation::default();
        for (index, node) in self.nodes.iter().enumerate() {
            let report = validate_program(node.kind, &node.value, true).map_err(|mut error| {
                error.program = Some(index);
                error
            })?;
            total.merge(report);
        }
        Ok(total)
    }

    /// Strict variant of [`ProgramTable::validate`]: unknown type names are errors too.
    pub fn validate_strict(&self) -> Result<Validation, SchemaError> {
        let mut total = Validation::default();
        for (index, node) in self.nodes.iter().enumerate() {
            let report = validate_program(node.kind, &node.value, false).map_err(|mut error| {
                error.program = Some(index);
                error
            })?;
            total.merge(report);
        }
        Ok(total)
    }

    /// Names (`kind:type`) of the typed nodes that are unknown to the parse registry, sorted.
    pub fn decode_typed(&self) -> Result<Vec<String>, IrError> {
        let report = self.validate().map_err(|error| IrError::at(0, error.to_string()))?;
        Ok(report
            .unsupported
            .iter()
            .map(|type_ref| format!("{}:{}", type_ref.kind.as_str(), type_ref.name))
            .collect())
    }

    /// Returns one typed root per FPRG record, dispatching on the record kind. Every tree is schema-validated
    /// first; a placed root must have a `feature` and a `placement` list of typed modifiers.
    pub fn typed_programs(&self) -> Result<Vec<TypedProgram>, IrError> {
        self.validate_strict()
            .map_err(|error| IrError::at(0, error.to_string()))?;
        self.nodes
            .iter()
            .map(|node| match node.kind {
                ProgramKind::Placed => placed_root(&node.value).map(TypedProgram::Placed),
                ProgramKind::Configured => self::features::decode_feature(&node.value)
                    .map(TypedProgram::Configured)
                    .map_err(|e| IrError::at(0, e.to_string())),
            })
            .collect()
    }

    /// Verifies that every program reference of every tree resolves: the `feature` of a placed root names a
    /// configured program, every other placed-holder field (see [`PLACED_HOLDER_FIELDS`]) names a placed
    /// program or holds an inline placed root, and no reference uses a tag (`#name`), which this image format
    /// cannot resolve. A dangling reference makes the image unusable, so decoding fails.
    pub fn check_references(&self) -> Result<(), IrError> {
        let mut placed = BTreeSet::new();
        let mut configured = BTreeSet::new();
        for node in &self.nodes {
            if let Some(name) = node.name.as_deref() {
                match node.kind {
                    ProgramKind::Placed => placed.insert(name),
                    ProgramKind::Configured => configured.insert(name),
                };
            }
        }
        let names = ReferenceNames {
            placed: &placed,
            configured: &configured,
        };
        for node in &self.nodes {
            match node.kind {
                ProgramKind::Placed => names.placed_root(&node.value)?,
                ProgramKind::Configured => names.walk(&node.value, None)?,
            }
        }
        Ok(())
    }

    pub fn placed_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| (node.kind == ProgramKind::Placed).then_some(index))
    }

    pub fn placed_count(&self) -> usize {
        self.nodes
            .iter()
            .filter(|node| node.kind == ProgramKind::Placed)
            .count()
    }

    /// Collects codec discriminator strings (`type`) from every value map.
    /// The Java report gives these strings semantic categories; this routine
    /// intentionally preserves names without guessing a registry category.
    pub fn discriminator_names(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        for node in &self.nodes {
            collect_discriminators(&node.value, &mut names);
        }
        names
    }

    /// Discovers codec discriminator names using the same field-family rules
    /// as the Java baker. This derives the coverage input from the actual FPRG
    /// trees instead of trusting the duplicated FMETA summary.
    pub fn reachable_types(&self, budget: &mut DecodeBudget) -> Result<Vec<TypeRef>, IrError> {
        let mut types = BTreeSet::new();
        for node in &self.nodes {
            let kind = match node.kind {
                ProgramKind::Placed => TypeKind::Placement,
                ProgramKind::Configured => TypeKind::Feature,
            };
            collect_typed_discriminators(&node.value, kind, &mut types, budget)?;
        }
        Ok(types.into_iter().collect())
    }
}

/// Fields of configured feature values (and inline placed roots) that hold placed-feature references.
pub const PLACED_HOLDER_FIELDS: &[&str] = &[
    "default",
    "feature",
    "feature_false",
    "feature_true",
    "features",
    "ground_feature",
    "root_feature",
    "vegetation_feature",
];

struct ReferenceNames<'a> {
    placed: &'a BTreeSet<&'a str>,
    configured: &'a BTreeSet<&'a str>,
}

impl ReferenceNames<'_> {
    fn unresolved(kind: &str, name: &str) -> IrError {
        IrError::at(0, format!("unresolved {kind} program reference `{name}`"))
    }

    fn placed_root(&self, value: &Value) -> Result<(), IrError> {
        let Value::Map(fields) = value else {
            return Err(IrError::at(0, "placed program root is not a map"));
        };
        let mut feature = None;
        for (key, child) in fields {
            match key.as_str() {
                "feature" => feature = Some(child),
                "placement" => self.walk(child, Some("placement"))?,
                _ => {}
            }
        }
        match feature {
            None => Err(IrError::at(0, "placed program root has no feature field")),
            Some(Value::Str(name)) if self.configured.contains(name.as_str()) => Ok(()),
            Some(Value::Str(name)) => Err(Self::unresolved("configured", name)),
            Some(inline) => self.walk(inline, None),
        }
    }

    fn walk(&self, value: &Value, field: Option<&str>) -> Result<(), IrError> {
        match value {
            Value::Str(name) => {
                if field.is_some_and(|field| PLACED_HOLDER_FIELDS.contains(&field))
                    && !self.placed.contains(name.as_str())
                {
                    return Err(Self::unresolved("placed", name));
                }
                Ok(())
            }
            Value::List(children) => children.iter().try_for_each(|child| self.walk(child, field)),
            Value::Map(fields) => {
                let has = |name: &str| fields.iter().any(|(key, _)| key == name);
                if has("feature") && has("placement") {
                    return self.placed_root(value);
                }
                let weighted = fields.iter().any(|(key, child)| {
                    key == "type" && matches!(child, Value::Str(name) if name == "minecraft:weighted_random_selector")
                });
                if weighted {
                    if let Some((_, Value::List(entries))) = fields.iter().find(|(key, _)| key == "features") {
                        for entry in entries {
                            if let Value::Map(entry_fields) = entry {
                                if let Some((_, data)) = entry_fields.iter().find(|(key, _)| key == "data") {
                                    self.walk(data, Some("feature"))?;
                                }
                            }
                        }
                    }
                }
                fields.iter().try_for_each(|(key, child)| self.walk(child, Some(key)))
            }
            _ => Ok(()),
        }
    }
}

fn placed_root(value: &Value) -> Result<PlacedRoot, IrError> {
    let Value::Map(fields) = value else {
        return Err(IrError::at(0, "placed program root is not a map"));
    };
    let mut feature = None;
    let mut placement = Vec::new();
    for (key, child) in fields {
        match (key.as_str(), child) {
            ("feature", Value::Str(name)) => feature = Some(FeatureRef::Named(name.clone())),
            ("feature", inline) => feature = Some(FeatureRef::Inline(inline.clone())),
            ("placement", Value::List(modifiers)) => {
                for modifier in modifiers {
                    placement.push(self::types::decode_placement(modifier).map_err(|e| IrError::at(0, e.to_string()))?);
                }
            }
            _ => return Err(IrError::at(0, format!("unexpected placed feature field `{key}`"))),
        }
    }
    let feature = feature.ok_or_else(|| IrError::at(0, "placed feature has no `feature`"))?;
    Ok(PlacedRoot { feature, placement })
}

fn collect_typed_discriminators(
    value: &Value,
    kind: TypeKind,
    out: &mut BTreeSet<TypeRef>,
    budget: &mut DecodeBudget,
) -> Result<(), IrError> {
    match value {
        Value::Map(fields) => {
            for (field, child) in fields {
                if field == "properties" {
                    continue; // block state property values are not type names
                }
                if let Value::Str(name) = child {
                    if field == "type" {
                        budget.charge(
                            core::mem::size_of::<TypeRef>()
                                .saturating_add(64)
                                .saturating_add(name.len()),
                            "FPRG reachable type index",
                        )?;
                        out.insert(TypeRef::new(kind, name.clone()));
                    } else if field == "predicate_type" {
                        budget.charge(
                            core::mem::size_of::<TypeRef>()
                                .saturating_add(64)
                                .saturating_add(name.len()),
                            "FPRG reachable type index",
                        )?;
                        out.insert(TypeRef::new(TypeKind::RuleTest, name.clone()));
                    }
                }
                collect_typed_discriminators(child, child_kind(field, kind), out, budget)?;
            }
        }
        Value::List(values) => {
            for child in values {
                collect_typed_discriminators(child, kind, out, budget)?;
            }
        }
        Value::Null
        | Value::Bool(_)
        | Value::I32(_)
        | Value::I64(_)
        | Value::F32(_)
        | Value::F64(_)
        | Value::Str(_) => {}
    }
    Ok(())
}

fn child_kind(field: &str, current: TypeKind) -> TypeKind {
    let key = field;
    if key.contains("predicate")
        || matches!(
            key,
            "allowed_search_condition"
                | "allowed_placement"
                | "allowed_tree_position"
                | "can_place_feature"
                | "can_place_on"
                | "can_replace"
                | "can_replace_with_air_or_fluid"
                | "can_replace_with_barrier"
                | "continue_through"
                | "if_true"
                | "match"
                | "project_through"
                | "replaceable_blocks"
                | "target"
                | "target_condition"
        )
    {
        return TypeKind::BlockPredicate;
    }
    if key == "placement" || key.ends_with("_placement") {
        return TypeKind::Placement;
    }
    if is_provider_field(key) {
        return TypeKind::Provider;
    }
    if key.contains("placer") {
        return TypeKind::Placer;
    }
    if key.contains("decorator") {
        return TypeKind::Decorator;
    }
    if key == "minimum_size" {
        return TypeKind::Size;
    }
    if matches!(key, "feature" | "features" | "sub_feature") {
        return TypeKind::Feature;
    }
    current
}

fn is_provider_field(key: &str) -> bool {
    if key.contains("provider") || matches!(key, "to_place" | "block" | "state") {
        return true;
    }
    matches!(
        key,
        "bend_length"
            | "branch_amount"
            | "branch_count"
            | "branch_end_offset_from_top"
            | "branch_horizontal_length"
            | "column_radius"
            | "column_reach"
            | "count"
            | "crown_height"
            | "data"
            | "density"
            | "depth"
            | "extra_branch_length"
            | "extra_branch_steps"
            | "height"
            | "height_scale"
            | "log_length"
            | "offset"
            | "outer_wall_distance"
            | "radius"
            | "rim_size"
            | "size"
            | "source"
            | "speleothem_block_layer_thickness"
            | "stalactite_bluntness"
            | "stalagmite_bluntness"
            | "trunk_height"
            | "trunk_offset_y"
            | "values"
            | "wetness"
            | "wind_speed"
            | "x"
            | "xz_offset"
            | "xz_radius"
            | "xz_size"
            | "y"
            | "y_offset"
            | "y_size"
            | "z"
    )
}

fn collect_discriminators(value: &Value, names: &mut BTreeSet<String>) {
    match value {
        Value::Map(fields) => {
            for (key, value) in fields {
                if key == "type" {
                    if let Value::Str(name) = value {
                        names.insert(name.clone());
                    }
                }
                collect_discriminators(value, names);
            }
        }
        Value::List(values) => values.iter().for_each(|value| collect_discriminators(value, names)),
        Value::Null
        | Value::Bool(_)
        | Value::I32(_)
        | Value::I64(_)
        | Value::F32(_)
        | Value::F64(_)
        | Value::Str(_) => {}
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }
    fn take(&mut self, length: usize) -> Result<&'a [u8], IrError> {
        let end = self
            .offset
            .checked_add(length)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| self.error("truncated FPRG section"))?;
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
    fn remaining_bytes(&self) -> &'a [u8] {
        &self.bytes[self.offset..]
    }
    fn advance(&mut self, length: usize) -> Result<(), IrError> {
        self.take(length).map(|_| ())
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

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }
    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::types::Discriminator;
    use super::*;

    fn typed_map(name: &str) -> Value {
        Value::Map(vec![("type".into(), Value::Str(name.into()))])
    }

    #[test]
    fn typed_loader_dispatches_on_record_kind_and_reports_unknown_types() {
        let table = ProgramTable {
            nodes: vec![
                ProgramNode {
                    kind: ProgramKind::Placed,
                    name: None,
                    value: Value::Map(vec![
                        ("feature".into(), typed_map("minecraft:future_feature")),
                        ("placement".into(), Value::List(vec![typed_map("minecraft:in_square")])),
                    ]),
                },
                ProgramNode {
                    kind: ProgramKind::Configured,
                    name: None,
                    value: typed_map("minecraft:no_op"),
                },
            ],
        };
        assert_eq!(table.decode_typed().unwrap(), vec!["feature:minecraft:future_feature"]);
        assert!(
            table.typed_programs().is_err(),
            "strict decode rejects the unknown feature type"
        );
    }

    #[test]
    fn typed_programs_split_placed_roots_and_configured_features() {
        let table = ProgramTable {
            nodes: vec![
                ProgramNode {
                    kind: ProgramKind::Placed,
                    name: Some("minecraft:a".into()),
                    value: Value::Map(vec![
                        ("feature".into(), Value::Str("minecraft:b".into())),
                        ("placement".into(), Value::List(vec![typed_map("minecraft:in_square")])),
                    ]),
                },
                ProgramNode {
                    kind: ProgramKind::Configured,
                    name: Some("minecraft:b".into()),
                    value: typed_map("minecraft:no_op"),
                },
            ],
        };
        let typed = table.typed_programs().unwrap();
        let TypedProgram::Placed(root) = &typed[0] else {
            panic!("record 0 is a placed root")
        };
        assert_eq!(root.feature, FeatureRef::Named("minecraft:b".into()));
        assert_eq!(root.placement.len(), 1);
        assert_eq!(
            root.placement[0].discriminator,
            Discriminator::Known(PlacementType::InSquare)
        );
        assert!(matches!(typed[1], TypedProgram::Configured(_)));
        assert!(table.check_references().is_ok());
    }

    #[test]
    fn dangling_references_are_rejected() {
        let table = ProgramTable {
            nodes: vec![ProgramNode {
                kind: ProgramKind::Placed,
                name: Some("minecraft:a".into()),
                value: Value::Map(vec![
                    ("feature".into(), Value::Str("minecraft:missing".into())),
                    ("placement".into(), Value::List(vec![])),
                ]),
            }],
        };
        assert!(table
            .check_references()
            .unwrap_err()
            .message
            .contains("minecraft:missing"));
    }

    #[test]
    fn program_values_round_trip_without_coercion() {
        // The configured root uses the type discriminator and a float probability.
        let table = ProgramTable {
            nodes: vec![ProgramNode {
                kind: ProgramKind::Configured,
                name: Some("minecraft:test".into()),
                value: Value::Map(vec![
                    ("chance".into(), Value::F32(0.125)),
                    ("type".into(), Value::Str("minecraft:ore".into())),
                ]),
            }],
        };
        let strings = StringTable::new(
            ["minecraft:ore", "minecraft:test", "type", "chance"]
                .into_iter()
                .map(str::to_owned),
        );
        let bytes = table.encode(&strings).unwrap();
        let decoded = ProgramTable::decode(&bytes, &strings).unwrap();
        assert_eq!(decoded, table);
        assert!(decoded.discriminator_names().contains("minecraft:ore"));
    }
}
