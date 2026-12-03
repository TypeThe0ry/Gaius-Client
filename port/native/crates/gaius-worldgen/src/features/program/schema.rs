//! Strict per-type schema validation of baked feature value trees.
//!
//! The field sets in `schema_data.rs` are generated from the live vanilla codecs by the JVM harness
//! (`MapCodec.keys` for every registered type, required-ness by removing each field from every baked node and
//! asking the vanilla codec to decode it again). A typed node (a map with a `type` discriminator, or a
//! `predicate_type` discriminator for rule tests) must therefore
//! - name a type that exists (known to the parse registry), otherwise it is `Unsupported` (lenient mode) or an
//!   error (strict mode),
//! - carry only fields of that type's schema, and
//! - carry every required field.
//!
//! This module validates; it does not build a second typed model. Execution packages consume the validated
//! [`Value`] trees.
//!
//! Provider types of several families (integer, float, height, block state) share one schema per type name; a
//! field is required only when every family that has the type requires it, and a field of any family is
//! accepted. Untyped sub-structures (block states, vertical anchors, weighted-list entries) are not checked
//! beyond what their parent type's field list implies.

use std::collections::BTreeSet;
use std::fmt;

use super::super::coverage::{is_parse_supported, TypeKind, TypeRef};
use super::super::value::Value;
use super::{child_kind, ProgramKind};

use super::schema_data::SCHEMAS;

/// `(kind, type name, probed node count, fields as (name, required))`.
pub type SchemaRow = (&'static str, &'static str, u32, &'static [(&'static str, bool)]);

const PLACED_ROOT: &str = "placed_feature";

/// Looks up the field schema of a typed node.
pub fn lookup(kind: TypeKind, name: &str) -> Option<&'static SchemaRow> {
    let kind = kind.as_str();
    SCHEMAS
        .binary_search_by(|row| (row.0, row.1.as_bytes()).cmp(&(kind, name.as_bytes())))
        .ok()
        .map(|index| &SCHEMAS[index])
}

fn placed_root_schema() -> &'static SchemaRow {
    let index = SCHEMAS
        .binary_search_by(|row| (row.0, row.1.as_bytes()).cmp(&("root", PLACED_ROOT.as_bytes())))
        .expect("schema table has the placed root row");
    &SCHEMAS[index]
}

/// Number of schema rows (every registered type of the profile plus the placed root).
pub fn schema_count() -> usize {
    SCHEMAS.len()
}

/// A schema violation with the position of the offending node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError {
    /// Index of the FPRG record, when known.
    pub program: Option<usize>,
    /// Field path from the program root, e.g. `placement[1].height`.
    pub path: String,
    pub message: String,
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.program {
            Some(program) => write!(f, "program {program} at `{}`: {}", self.path, self.message),
            None => write!(f, "at `{}`: {}", self.path, self.message),
        }
    }
}

impl std::error::Error for SchemaError {}

/// Result of validating a set of trees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Validation {
    /// Number of typed nodes whose fields were checked against a schema row.
    pub checked_nodes: usize,
    /// Number of placed-feature roots (`feature` + `placement`) checked.
    pub placed_roots: usize,
    /// Typed nodes of a type that is parse-supported but has no schema row (none in a 26.3 profile).
    pub schema_less: BTreeSet<TypeRef>,
    /// Typed nodes whose type is unknown to the parse registry (lenient mode only).
    pub unsupported: BTreeSet<TypeRef>,
}

impl Validation {
    pub fn merge(&mut self, other: Validation) {
        self.checked_nodes += other.checked_nodes;
        self.placed_roots += other.placed_roots;
        self.schema_less.extend(other.schema_less);
        self.unsupported.extend(other.unsupported);
    }
}

struct Walker {
    lenient: bool,
    out: Validation,
}

fn error(path: &str, message: impl Into<String>) -> SchemaError {
    SchemaError {
        program: None,
        path: path.to_owned(),
        message: message.into(),
    }
}

fn join(path: &str, field: &str) -> String {
    if path.is_empty() {
        field.to_owned()
    } else {
        format!("{path}.{field}")
    }
}

/// Validates the value tree of one program record. `lenient` turns an unknown type name into an
/// `unsupported` entry instead of an error; unknown fields and missing required fields of known types are
/// always errors.
pub fn validate_program(kind: ProgramKind, value: &Value, lenient: bool) -> Result<Validation, SchemaError> {
    let mut walker = Walker {
        lenient,
        out: Validation::default(),
    };
    match kind {
        ProgramKind::Placed => walker.placed_root(value, "")?,
        ProgramKind::Configured => walker.value(value, TypeKind::Feature, "")?,
    }
    Ok(walker.out)
}

/// Checks the fields of one typed node (shallow: nested nodes are not visited).
pub fn check_node(kind: TypeKind, value: &Value) -> Result<(), SchemaError> {
    let mut walker = Walker {
        lenient: false,
        out: Validation::default(),
    };
    walker.node(value, kind, "")
}

impl Walker {
    fn placed_root(&mut self, value: &Value, path: &str) -> Result<(), SchemaError> {
        let Value::Map(fields) = value else {
            return Err(error(path, "placed program root is not a map"));
        };
        let row = placed_root_schema();
        for (key, _) in fields {
            if !row.3.iter().any(|(name, _)| name == key) {
                return Err(error(&join(path, key), "unknown field of a placed feature"));
            }
        }
        for (name, required) in row.3 {
            if *required && !fields.iter().any(|(key, _)| key == name) {
                return Err(error(
                    path,
                    format!("missing required field `{name}` of a placed feature"),
                ));
            }
        }
        self.out.placed_roots += 1;
        for (key, child) in fields {
            let child_path = join(path, key);
            match (key.as_str(), child) {
                ("feature", Value::Str(_)) => {}
                ("feature", inline) => self.value(inline, TypeKind::Feature, &child_path)?,
                (_, child) => self.value(child, TypeKind::Placement, &child_path)?,
            }
        }
        Ok(())
    }

    /// Checks `value` (a node or any container) whose enclosing field classifies it as `kind`.
    fn value(&mut self, value: &Value, kind: TypeKind, path: &str) -> Result<(), SchemaError> {
        match value {
            Value::Map(fields) => {
                let has = |name: &str| fields.iter().any(|(key, _)| key == name);
                if has("feature") && has("placement") && !has("type") {
                    return self.placed_root(value, path);
                }
                if fields
                    .iter()
                    .any(|(key, child)| key == "type" && matches!(child, Value::Str(_)))
                {
                    self.node(value, kind, path)?;
                } else if fields
                    .iter()
                    .any(|(key, child)| key == "predicate_type" && matches!(child, Value::Str(_)))
                {
                    self.node(value, TypeKind::RuleTest, path)?;
                }
                for (key, child) in fields {
                    if key == "properties" {
                        continue; // block state property values are not type names
                    }
                    self.value(child, child_kind(key, kind), &join(path, key))?;
                }
                Ok(())
            }
            Value::List(children) => {
                for (index, child) in children.iter().enumerate() {
                    self.value(child, kind, &format!("{path}[{index}]"))?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn node(&mut self, value: &Value, kind: TypeKind, path: &str) -> Result<(), SchemaError> {
        let Value::Map(fields) = value else {
            return Err(error(path, "typed node is not a map"));
        };
        let discriminator = if kind == TypeKind::RuleTest {
            "predicate_type"
        } else {
            "type"
        };
        let mut name = None;
        for (key, child) in fields {
            if key == discriminator {
                match child {
                    Value::Str(text) => name = Some(text.as_str()),
                    _ => return Err(error(&join(path, key), "discriminator must be a string")),
                }
            }
        }
        let Some(name) = name else {
            return Err(error(path, format!("missing `{discriminator}` discriminator")));
        };
        let type_ref = TypeRef::new(kind, name);
        let Some(row) = lookup(kind, name) else {
            if is_parse_supported(kind, name) {
                self.out.schema_less.insert(type_ref);
                return Ok(());
            }
            if self.lenient {
                self.out.unsupported.insert(type_ref);
                return Ok(());
            }
            return Err(error(path, format!("unknown {} type `{name}`", kind.as_str())));
        };
        for (key, _) in fields {
            if key != discriminator && !row.3.iter().any(|(field, _)| field == key) {
                return Err(error(
                    &join(path, key),
                    format!("unknown field of {} type `{name}`", kind.as_str()),
                ));
            }
        }
        for (field, required) in row.3 {
            if *required && !fields.iter().any(|(key, _)| key == field) {
                return Err(error(
                    path,
                    format!("missing required field `{field}` of {} type `{name}`", kind.as_str()),
                ));
            }
        }
        self.out.checked_nodes += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(fields: Vec<(&str, Value)>) -> Value {
        let mut fields: Vec<(String, Value)> = fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        fields.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
        Value::Map(fields)
    }

    fn typed(name: &str, mut fields: Vec<(&str, Value)>) -> Value {
        fields.push(("type", Value::Str(name.to_owned())));
        map(fields)
    }

    #[test]
    fn table_is_sorted_and_has_every_family() {
        assert!(SCHEMAS
            .windows(2)
            .all(|pair| (pair[0].0, pair[0].1.as_bytes()) < (pair[1].0, pair[1].1.as_bytes())));
        for (kind, name) in [
            (TypeKind::Feature, "minecraft:ore"),
            (TypeKind::Placement, "minecraft:count"),
            (TypeKind::BlockPredicate, "minecraft:matching_blocks"),
            (TypeKind::Provider, "minecraft:uniform"),
            (TypeKind::Placer, "minecraft:straight_trunk_placer"),
            (TypeKind::Decorator, "minecraft:beehive"),
            (TypeKind::Size, "minecraft:two_layers_feature_size"),
            (TypeKind::RuleTest, "minecraft:tag_match"),
        ] {
            assert!(lookup(kind, name).is_some(), "{}:{name}", kind.as_str());
        }
        assert_eq!(placed_root_schema().3.len(), 2);
    }

    #[test]
    fn unknown_and_missing_fields_are_named() {
        let valid = typed("minecraft:count", vec![("count", Value::I32(3))]);
        check_node(TypeKind::Placement, &valid).unwrap();
        let unknown = typed(
            "minecraft:count",
            vec![("count", Value::I32(3)), ("extra", Value::Bool(true))],
        );
        let failure = check_node(TypeKind::Placement, &unknown).unwrap_err();
        assert!(
            failure.message.contains("unknown field") && failure.path == "extra",
            "{failure}"
        );
        let missing = typed("minecraft:count", vec![]);
        let failure = check_node(TypeKind::Placement, &missing).unwrap_err();
        assert!(failure.message.contains("missing required field `count`"), "{failure}");
    }

    #[test]
    fn placed_root_and_nested_nodes_are_walked() {
        let root = map(vec![
            ("feature", Value::Str("minecraft:x".into())),
            (
                "placement",
                Value::List(vec![
                    typed("minecraft:count", vec![("count", Value::I32(3))]),
                    typed("minecraft:in_square", vec![]),
                ]),
            ),
        ]);
        let report = validate_program(ProgramKind::Placed, &root, false).unwrap();
        assert_eq!((report.placed_roots, report.checked_nodes), (1, 2));

        let nested_bad = map(vec![
            ("feature", Value::Str("minecraft:x".into())),
            (
                "placement",
                Value::List(vec![typed(
                    "minecraft:count",
                    vec![("count", Value::I32(3)), ("bogus", Value::Null)],
                )]),
            ),
        ]);
        let failure = validate_program(ProgramKind::Placed, &nested_bad, false).unwrap_err();
        assert_eq!(failure.path, "placement[0].bogus");

        let extra_root_field = map(vec![
            ("feature", Value::Str("minecraft:x".into())),
            ("placement", Value::List(vec![])),
            ("surprise", Value::I32(1)),
        ]);
        assert!(validate_program(ProgramKind::Placed, &extra_root_field, false).is_err());
    }

    #[test]
    fn unknown_types_are_errors_when_strict_and_reported_when_lenient() {
        let tree = typed("minecraft:future_feature", vec![]);
        assert!(validate_program(ProgramKind::Configured, &tree, false).is_err());
        let report = validate_program(ProgramKind::Configured, &tree, true).unwrap();
        assert!(report
            .unsupported
            .contains(&TypeRef::new(TypeKind::Feature, "minecraft:future_feature")));
    }

    #[test]
    fn block_state_properties_are_not_type_names() {
        let tree = typed(
            "minecraft:simple_block",
            vec![(
                "to_place",
                map(vec![
                    ("id", Value::Str("minecraft:oak_slab".into())),
                    ("properties", map(vec![("type", Value::Str("top".into()))])),
                ]),
            )],
        );
        let report = validate_program(ProgramKind::Configured, &tree, false).unwrap();
        assert_eq!(report.checked_nodes, 1);
    }
}
