//! Differential verification of a decoded FEATURES image against a fresh vanilla fixture.
//!
//! The fixture is a text file written by the JVM golden harness in the same run that baked the image, from
//! live vanilla objects and through code paths that do not touch the baker (see the fixture dump in
//! `port/native/golden/features/wp1`). One fact per line:
//!
//! ```text
//! B <registry id> <block> <class> <prop=v1|v2;prop2=...|->      block table, properties sorted by name
//! BC <class> <canSurvive 0/1><updateShape 0/1>                  block class behaviour (reflection)
//! SN <state count>
//! S <id> <block> <flags hex> <fluid|-> <level> <sturdy hex> <prop=value,...|->
//! SV <id> <property> <value> <result id>                        sampled setValue results
//! SVALL <count> <sha256>                                        every (state, property, value) setValue result
//! T <tag> <block,...|->                                         block tag members (all registry tags)
//! SEQSTEPS <step count>
//! SEQ <step> <index> <placed name|?inline>                      the generator's featuresPerStep
//! BI <id> <biome> <precipitation> <temperature bits hex> <downfall bits hex> <temperature modifier>
//! BS <biome> <step> <index,...|->                               per-step feature sequence indices
//! HF <biome> <placed name,...|->                                hasFeature(placed) over every named placed
//! R <kind> <registry> <name,...>                                live type registries by closure kind
//! P <0|1> <name> <typed canonical JSON>                         fresh codec encoding of every named program
//! IMAGE <sha256> <bytes>                                        the image the facts were taken with
//! ```
//!
//! Every `check_*` function returns the list of differences (empty = the image agrees with vanilla), capped at
//! [`MAX_REPORTED`] lines per check. Fixtures may be subsets: rows that are absent are not checked, except
//! where a check says otherwise.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::coverage::{BehaviorClass, TypeKind};
use super::ir::DecodedFeatureIr;
use super::program::{ProgramKind, ProgramNode};
use super::sha256::digest_zeroed;
use super::value::Value;

/// Maximum number of difference lines kept per check.
pub const MAX_REPORTED: usize = 20;

#[derive(Clone, Debug, Default)]
pub struct Fixture {
    pub blocks: Vec<FixtureBlock>,
    pub behaviour: BTreeMap<String, u8>,
    pub state_count: Option<usize>,
    pub states: Vec<FixtureState>,
    pub set_value_samples: Vec<(u32, String, String, u32)>,
    pub set_value_all: Option<(usize, String)>,
    pub tags: BTreeMap<String, Vec<String>>,
    pub sequence_steps: Option<usize>,
    pub sequence: BTreeMap<(usize, usize), String>,
    pub biomes: Vec<FixtureBiome>,
    pub step_lists: BTreeMap<(String, usize), Vec<u32>>,
    pub has_feature: BTreeMap<String, BTreeSet<String>>,
    pub registries: BTreeMap<String, BTreeSet<String>>,
    pub programs: BTreeMap<(u8, String), String>,
    pub image: Option<(String, usize)>,
    pub named_placed_total: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct FixtureBlock {
    pub id: u32,
    pub name: String,
    pub class_name: String,
    pub properties: Vec<(String, Vec<String>)>,
}

#[derive(Clone, Debug)]
pub struct FixtureState {
    pub id: u32,
    pub block: String,
    pub flags: u64,
    pub fluid: Option<String>,
    pub level: u8,
    pub sturdy: u32,
    pub properties: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct FixtureBiome {
    pub id: u32,
    pub name: String,
    pub precipitation: bool,
    pub temperature_bits: u32,
    pub downfall_bits: u32,
    pub modifier: String,
}

fn list(field: &str) -> Vec<String> {
    if field == "-" {
        Vec::new()
    } else {
        field.split(',').map(str::to_owned).collect()
    }
}

impl Fixture {
    /// Parses a fixture text. Unknown line types are ignored (the dump may carry extra diagnostics).
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut fixture = Self::default();
        for (number, line) in text.lines().enumerate() {
            let at = |message: &str| format!("fixture line {}: {message}", number + 1);
            let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
            let fields: Vec<&str> = rest.split(' ').collect();
            let num = |index: usize| -> Result<u64, String> {
                fields
                    .get(index)
                    .and_then(|field| field.parse::<u64>().ok())
                    .ok_or_else(|| at("bad number"))
            };
            let hex = |index: usize| -> Result<u64, String> {
                fields
                    .get(index)
                    .and_then(|field| u64::from_str_radix(field, 16).ok())
                    .ok_or_else(|| at("bad hex number"))
            };
            let text_field = |index: usize| -> Result<&str, String> {
                fields.get(index).copied().ok_or_else(|| at("missing field"))
            };
            match kind {
                "B" => {
                    let properties = match text_field(3)? {
                        "-" => Vec::new(),
                        spec => spec
                            .split(';')
                            .map(|part| {
                                let (name, values) = part.split_once('=').ok_or_else(|| at("bad property"))?;
                                Ok((name.to_owned(), values.split('|').map(str::to_owned).collect()))
                            })
                            .collect::<Result<_, String>>()?,
                    };
                    fixture.blocks.push(FixtureBlock {
                        id: num(0)? as u32,
                        name: text_field(1)?.to_owned(),
                        class_name: text_field(2)?.to_owned(),
                        properties,
                    });
                }
                "BC" => {
                    let flags = text_field(1)?.as_bytes();
                    if flags.len() != 2 {
                        return Err(at("bad behaviour flags"));
                    }
                    fixture.behaviour.insert(
                        text_field(0)?.to_owned(),
                        u8::from(flags[0] == b'1') | (u8::from(flags[1] == b'1') << 1),
                    );
                }
                "SN" => fixture.state_count = Some(num(0)? as usize),
                "S" => {
                    let properties = match text_field(6)? {
                        "-" => Vec::new(),
                        spec => spec
                            .split(',')
                            .map(|part| {
                                let (name, value) = part.split_once('=').ok_or_else(|| at("bad state property"))?;
                                Ok((name.to_owned(), value.to_owned()))
                            })
                            .collect::<Result<_, String>>()?,
                    };
                    fixture.states.push(FixtureState {
                        id: num(0)? as u32,
                        block: text_field(1)?.to_owned(),
                        flags: hex(2)?,
                        fluid: (text_field(3)? != "-").then(|| text_field(3).unwrap().to_owned()),
                        level: num(4)? as u8,
                        sturdy: hex(5)? as u32,
                        properties,
                    });
                }
                "SV" => fixture.set_value_samples.push((
                    num(0)? as u32,
                    text_field(1)?.to_owned(),
                    text_field(2)?.to_owned(),
                    num(3)? as u32,
                )),
                "SVALL" => fixture.set_value_all = Some((num(0)? as usize, text_field(1)?.to_owned())),
                "T" => {
                    fixture.tags.insert(text_field(0)?.to_owned(), list(text_field(1)?));
                }
                "SEQSTEPS" => fixture.sequence_steps = Some(num(0)? as usize),
                "SEQ" => {
                    fixture
                        .sequence
                        .insert((num(0)? as usize, num(1)? as usize), text_field(2)?.to_owned());
                }
                "BI" => fixture.biomes.push(FixtureBiome {
                    id: num(0)? as u32,
                    name: text_field(1)?.to_owned(),
                    precipitation: num(2)? != 0,
                    temperature_bits: hex(3)? as u32,
                    downfall_bits: hex(4)? as u32,
                    modifier: text_field(5)?.to_owned(),
                }),
                "BS" => {
                    let indices = list(text_field(2)?)
                        .iter()
                        .map(|value| value.parse::<u32>().map_err(|_| at("bad sequence index")))
                        .collect::<Result<_, _>>()?;
                    fixture
                        .step_lists
                        .insert((text_field(0)?.to_owned(), num(1)? as usize), indices);
                }
                "HF" => {
                    fixture
                        .has_feature
                        .insert(text_field(0)?.to_owned(), list(text_field(1)?).into_iter().collect());
                }
                "R" => {
                    fixture
                        .registries
                        .entry(text_field(0)?.to_owned())
                        .or_default()
                        .extend(list(text_field(2)?));
                }
                "P" => {
                    let (name, tree) = fields
                        .get(1..)
                        .and_then(|tail| tail.split_first())
                        .ok_or_else(|| at("bad program row"))?;
                    fixture
                        .programs
                        .insert((num(0)? as u8, (*name).to_owned()), tree.join(" "));
                }
                "IMAGE" => fixture.image = Some((text_field(0)?.to_owned(), num(1)? as usize)),
                "NAMEDPLACED" => fixture.named_placed_total = Some(num(0)? as usize),
                _ => {}
            }
        }
        Ok(fixture)
    }
}

fn push(out: &mut Vec<String>, message: String) {
    if out.len() < MAX_REPORTED {
        out.push(message);
    } else if out.len() == MAX_REPORTED {
        out.push("... more differences suppressed".to_owned());
    }
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest_zeroed(bytes, 0, 0) {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Typed canonical rendering of a value tree: sorted keys, `i32` as decimal, `i64` as `L<decimal>`, `f32` as
/// `f<raw bits hex>`, `f64` as `d<raw bits hex>`, JSON string escapes for quote, backslash and control
/// characters. Identical to the fixture dump's rendering of the fresh vanilla encoding.
pub fn render(value: &Value) -> String {
    let mut out = String::new();
    render_into(value, &mut out);
    out
}

fn render_into(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::I32(number) => {
            let _ = write!(out, "{number}");
        }
        Value::I64(number) => {
            let _ = write!(out, "L{number}");
        }
        Value::F32(number) => {
            let _ = write!(out, "f{:x}", number.to_bits());
        }
        Value::F64(number) => {
            let _ = write!(out, "d{:x}", number.to_bits());
        }
        Value::Str(text) => quote(text, out),
        Value::List(children) => {
            out.push('[');
            for (index, child) in children.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                render_into(child, out);
            }
            out.push(']');
        }
        Value::Map(fields) => {
            out.push('{');
            for (index, (key, child)) in fields.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                quote(key, out);
                out.push(':');
                render_into(child, out);
            }
            out.push('}');
        }
    }
}

fn quote(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Image identity: the fixture records the digest and length of the image its facts belong to.
pub fn check_image_identity(image_bytes: &[u8], fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    match &fixture.image {
        None => push(&mut diffs, "fixture has no IMAGE line".to_owned()),
        Some((sha, length)) => {
            if *length != image_bytes.len() {
                push(
                    &mut diffs,
                    format!("image length {} != fixture {length}", image_bytes.len()),
                );
            }
            let actual = sha256_hex(image_bytes);
            if &actual != sha {
                push(&mut diffs, format!("image sha256 {actual} != fixture {sha}"));
            }
        }
    }
    diffs
}

/// Block table: ids, names, class names and property domains (names and value lists, in sorted order).
pub fn check_blocks(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    let blocks = &image.blocks.blocks;
    if blocks.len() != fixture.blocks.len() {
        push(
            &mut diffs,
            format!("block count {} != vanilla {}", blocks.len(), fixture.blocks.len()),
        );
    }
    for (decoded, vanilla) in blocks.iter().zip(&fixture.blocks) {
        let properties: Vec<(&str, Vec<&str>)> = decoded
            .properties
            .iter()
            .map(|property| {
                (
                    property.name.as_str(),
                    property.values.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        let expected: Vec<(&str, Vec<&str>)> = vanilla
            .properties
            .iter()
            .map(|(name, values)| (name.as_str(), values.iter().map(String::as_str).collect()))
            .collect();
        if decoded.registry_id != vanilla.id
            || decoded.name != vanilla.name
            || decoded.class_name != vanilla.class_name
            || properties != expected
        {
            push(
                &mut diffs,
                format!(
                    "block {} differs: image ({} {} {} {:?}) vs vanilla ({} {} {} {:?})",
                    vanilla.id,
                    decoded.registry_id,
                    decoded.name,
                    decoded.class_name,
                    properties,
                    vanilla.id,
                    vanilla.name,
                    vanilla.class_name,
                    expected
                ),
            );
        }
    }
    diffs
}

/// Class behaviour rows against reflection: the two override bits agree and no class is marked unknown.
pub fn check_behaviour(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut seen = BTreeSet::new();
    for row in &image.metadata.behavior_classes {
        seen.insert(row.name.as_str());
        match fixture.behaviour.get(&row.name) {
            None => push(
                &mut diffs,
                format!("behaviour class {} is absent from vanilla", row.name),
            ),
            Some(&expected) => {
                if row.flags & (BehaviorClass::CAN_SURVIVE | BehaviorClass::UPDATE_SHAPE) != expected {
                    push(
                        &mut diffs,
                        format!(
                            "behaviour class {}: image flags {:#x} vs vanilla {expected:#x}",
                            row.name, row.flags
                        ),
                    );
                }
                if row.flags & BehaviorClass::UNKNOWN != 0 {
                    push(&mut diffs, format!("behaviour class {} is marked unknown", row.name));
                }
            }
        }
    }
    for name in fixture.behaviour.keys() {
        if !seen.contains(name.as_str()) {
            push(&mut diffs, format!("vanilla block class {name} has no behaviour row"));
        }
    }
    // Every block class named by FBLK must have a row.
    for block in &image.blocks.blocks {
        if image.metadata.behavior_of(&block.class_name).is_none() {
            push(
                &mut diffs,
                format!("block {} class {} has no behaviour row", block.name, block.class_name),
            );
        }
    }
    diffs
}

/// State flags, fluid, sturdy faces and property values of every fixture state row.
pub fn check_states(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    if let Some(count) = fixture.state_count {
        if count != image.blocks.states.len() {
            push(
                &mut diffs,
                format!("state count {} != vanilla {count}", image.blocks.states.len()),
            );
        }
    }
    for row in &fixture.states {
        let Some(state) = image.blocks.state(row.id) else {
            push(&mut diffs, format!("state {} is missing from the image", row.id));
            continue;
        };
        let block = &image.blocks.blocks[state.block_index as usize];
        let ordinals = image.blocks.property_values(state);
        let properties: Vec<(&str, &str)> = block
            .properties
            .iter()
            .zip(ordinals)
            .map(|(property, &ordinal)| (property.name.as_str(), property.values[ordinal as usize].as_str()))
            .collect();
        let expected: Vec<(&str, &str)> = row
            .properties
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        if block.name != row.block
            || (state.flags & 0x7f) != row.flags
            || image.blocks.fluid_kind(state) != row.fluid.as_deref()
            || state.fluid_level != row.level
            || state.sturdy_mask != row.sturdy
            || properties != expected
        {
            push(
                &mut diffs,
                format!(
                    "state {}: image ({} flags {:#x} fluid {:?} level {} sturdy {:#x} {:?}) vs vanilla ({} flags {:#x} fluid {:?} level {} sturdy {:#x} {:?})",
                    row.id,
                    block.name,
                    state.flags,
                    image.blocks.fluid_kind(state),
                    state.fluid_level,
                    state.sturdy_mask,
                    properties,
                    row.block,
                    row.flags,
                    row.fluid,
                    row.level,
                    row.sturdy,
                    expected
                ),
            );
        }
    }
    diffs
}

/// `set_value` against vanilla `setValue`: the digest over every (state, property, value) result in the
/// dump's enumeration order, the sampled rows, the identity case, `state_id` round trips of every state and
/// `copy_properties` onto the state's own block.
pub fn check_set_value(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    let table = &image.blocks;
    if let Some((expected_count, expected_sha)) = &fixture.set_value_all {
        let mut lines = String::new();
        let mut count = 0usize;
        for (index, state) in table.states.iter().enumerate() {
            let block = &table.blocks[state.block_index as usize];
            for property in &block.properties {
                for value in &property.values {
                    match table.set_value(index, &property.name, value) {
                        Some(result) => {
                            let _ = writeln!(lines, "{} {} {} {}", state.global_id, property.name, value, result);
                        }
                        None => push(
                            &mut diffs,
                            format!(
                                "set_value({}, {}, {}) has no result",
                                state.global_id, property.name, value
                            ),
                        ),
                    }
                    count += 1;
                }
            }
        }
        if count != *expected_count {
            push(
                &mut diffs,
                format!("set_value enumeration count {count} != vanilla {expected_count}"),
            );
        }
        let actual = sha256_hex(lines.as_bytes());
        if &actual != expected_sha {
            push(
                &mut diffs,
                format!("set_value enumeration sha256 {actual} != vanilla {expected_sha}"),
            );
        }
    }
    for (id, property, value, expected) in &fixture.set_value_samples {
        let Some(index) = table.states.iter().position(|state| state.global_id == *id) else {
            push(&mut diffs, format!("set_value sample state {id} missing"));
            continue;
        };
        let actual = table.set_value(index, property, value);
        if actual != Some(*expected) {
            push(
                &mut diffs,
                format!("set_value({id}, {property}, {value}) = {actual:?} vs vanilla {expected}"),
            );
        }
    }
    for (index, state) in table.states.iter().enumerate() {
        let block = &table.blocks[state.block_index as usize];
        let ordinals = table.property_values(state);
        let properties: Vec<(&str, &str)> = block
            .properties
            .iter()
            .zip(ordinals)
            .map(|(property, &ordinal)| (property.name.as_str(), property.values[ordinal as usize].as_str()))
            .collect();
        if table.state_id(state.block_index as usize, &properties) != Some(state.global_id) {
            push(
                &mut diffs,
                format!("state_id round trip fails for state {}", state.global_id),
            );
        }
        if table.copy_properties(index, state.block_index as usize) != Some(state.global_id) {
            push(
                &mut diffs,
                format!("copy_properties onto own block fails for state {}", state.global_id),
            );
        }
        if let Some(property) = block.properties.first() {
            let own = &property.values[ordinals[0] as usize];
            if table.set_value(index, &property.name, own) != Some(state.global_id) {
                push(
                    &mut diffs,
                    format!("set_value to own value changes state {}", state.global_id),
                );
            }
        }
    }
    diffs
}

/// Tag membership by block name. Every image tag must exist in the fixture and list the same blocks; the
/// fixture covers all registry tags, so an extra image tag is a difference.
pub fn check_tags(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    for tag in &image.tags.tags {
        let name = tag.name.as_str();
        let Some(expected) = fixture.tags.get(name) else {
            if tag.bound {
                push(
                    &mut diffs,
                    format!("tag {name} is bound in the image but unknown to vanilla"),
                );
            }
            continue;
        };
        if !tag.bound {
            push(
                &mut diffs,
                format!("tag {name} is unbound in the image but vanilla has it"),
            );
            continue;
        }
        let mut members: Vec<&str> = tag
            .block_indices
            .iter()
            .map(|&index| image.blocks.blocks[index as usize].name.as_str())
            .collect();
        members.sort_unstable();
        let mut wanted: Vec<&str> = expected.iter().map(String::as_str).collect();
        wanted.sort_unstable();
        if members != wanted {
            push(
                &mut diffs,
                format!(
                    "tag {name}: image has {} members, vanilla {}; first difference {:?}",
                    members.len(),
                    wanted.len(),
                    {
                        let image_set: BTreeSet<&str> = members.iter().copied().collect();
                        let vanilla_set: BTreeSet<&str> = wanted.iter().copied().collect();
                        (
                            image_set.difference(&vanilla_set).next().copied(),
                            vanilla_set.difference(&image_set).next().copied(),
                        )
                    }
                ),
            );
        }
    }
    diffs
}

/// The generator's own `featuresPerStep`: slot counts per step, and the program name in every slot.
pub fn check_sequence(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut per_step: BTreeMap<usize, usize> = BTreeMap::new();
    for (step, _) in fixture.sequence.keys() {
        *per_step.entry(*step).or_default() += 1;
    }
    if fixture
        .sequence_steps
        .is_some_and(|steps| steps != image.sequence.steps.len())
    {
        push(
            &mut diffs,
            format!(
                "step count {} != vanilla {:?}",
                image.sequence.steps.len(),
                fixture.sequence_steps
            ),
        );
    }
    for (step, slots) in image.sequence.steps.iter().enumerate() {
        if !fixture.sequence.is_empty() && per_step.get(&step).copied().unwrap_or(0) != slots.len() {
            push(
                &mut diffs,
                format!(
                    "step {step}: {} slots vs vanilla {}",
                    slots.len(),
                    per_step.get(&step).copied().unwrap_or(0)
                ),
            );
        }
        for (index, slot) in slots.iter().enumerate() {
            let Some(expected) = fixture.sequence.get(&(step, index)) else {
                continue;
            };
            let actual = slot.map(|program| {
                image.programs.nodes[program as usize]
                    .name
                    .as_deref()
                    .unwrap_or("?inline")
            });
            // Prefix steps keep their slot count but carry no program.
            let wanted = if step < image.metadata.from_step as usize {
                None
            } else {
                Some(expected.as_str())
            };
            if actual != wanted {
                push(
                    &mut diffs,
                    format!("sequence step {step} slot {index}: image {actual:?} vs vanilla {wanted:?}"),
                );
            }
        }
    }
    diffs
}

/// Per-biome identity and climate, per-step sequence indices and `hasFeature` for every named placed feature.
pub fn check_biomes(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    if image.biomes.biomes.len() != fixture.biomes.len() && !fixture.biomes.is_empty() {
        push(
            &mut diffs,
            format!(
                "biome count {} != vanilla {}",
                image.biomes.biomes.len(),
                fixture.biomes.len()
            ),
        );
    }
    let placed: Vec<(usize, &ProgramNode)> = image
        .programs
        .nodes
        .iter()
        .filter(|node| node.kind == ProgramKind::Placed)
        .enumerate()
        .collect();
    for vanilla in &fixture.biomes {
        let Some((index, biome)) = image
            .biomes
            .biomes
            .iter()
            .enumerate()
            .find(|(_, biome)| biome.name == vanilla.name)
        else {
            push(&mut diffs, format!("biome {} is missing from the image", vanilla.name));
            continue;
        };
        if biome.global_id != vanilla.id
            || biome.has_precipitation != vanilla.precipitation
            || biome.temperature.to_bits() != vanilla.temperature_bits
            || biome.downfall.to_bits() != vanilla.downfall_bits
            || biome.frozen_temperature_modifier != (vanilla.modifier == "frozen")
        {
            push(
                &mut diffs,
                format!(
                    "biome {}: image (id {} precipitation {} temperature {:#x} downfall {:#x} frozen {}) vs vanilla (id {} precipitation {} temperature {:#x} downfall {:#x} modifier {})",
                    vanilla.name,
                    biome.global_id,
                    biome.has_precipitation,
                    biome.temperature.to_bits(),
                    biome.downfall.to_bits(),
                    biome.frozen_temperature_modifier,
                    vanilla.id,
                    vanilla.precipitation,
                    vanilla.temperature_bits,
                    vanilla.downfall_bits,
                    vanilla.modifier
                ),
            );
        }
        for (step, indices) in biome.step_indices.iter().enumerate() {
            if let Some(expected) = fixture.step_lists.get(&(vanilla.name.clone(), step)) {
                if expected != indices {
                    push(
                        &mut diffs,
                        format!(
                            "biome {} step {step}: image {indices:?} vs vanilla {expected:?}",
                            vanilla.name
                        ),
                    );
                }
            }
        }
        if let Some(expected) = fixture.has_feature.get(&vanilla.name) {
            for (placed_index, node) in &placed {
                let actual = image.biomes.has_feature(index, *placed_index).unwrap_or(false);
                let wanted = node.name.as_ref().is_some_and(|name| expected.contains(name));
                if actual != wanted {
                    push(
                        &mut diffs,
                        format!(
                            "hasFeature({}, {}) = {actual} vs vanilla {wanted}",
                            vanilla.name,
                            node.name.as_deref().unwrap_or("<inline>")
                        ),
                    );
                }
            }
            // Every named placed feature of vanilla's answer must exist in the image as well when the
            // biome step lists use it (otherwise the bit table could not express it).
            for name in expected {
                let in_image = placed
                    .iter()
                    .any(|(_, node)| node.name.as_deref() == Some(name.as_str()));
                let in_steps = fixture
                    .sequence
                    .iter()
                    .any(|((step, _), slot)| *step >= image.metadata.from_step as usize && slot == name);
                if in_steps && !in_image {
                    push(
                        &mut diffs,
                        format!(
                            "sequence feature {name} used by {} is missing from the image",
                            vanilla.name
                        ),
                    );
                }
            }
        }
    }
    diffs
}

/// Named program trees against the fresh vanilla encoding (typed canonical rendering, so `float` and
/// `double` widths and every optional field are compared).
pub fn check_programs(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut checked = 0usize;
    for node in &image.programs.nodes {
        let Some(name) = node.name.as_ref() else {
            // An unnamed (inline) program has no registry identity: its canonical rendering must occur
            // verbatim inside the fresh encoding of some named program.
            let actual = render(&node.value);
            if !fixture.programs.is_empty() && !fixture.programs.values().any(|tree| tree.contains(&actual)) {
                push(
                    &mut diffs,
                    format!("unnamed program is not a subtree of any vanilla program: {actual:.120}"),
                );
            }
            continue;
        };
        let kind = match node.kind {
            ProgramKind::Placed => 0u8,
            ProgramKind::Configured => 1u8,
        };
        match fixture.programs.get(&(kind, name.clone())) {
            None => push(
                &mut diffs,
                format!("program {kind}:{name} is not a vanilla registry entry"),
            ),
            Some(expected) => {
                checked += 1;
                let actual = render(&node.value);
                if &actual != expected {
                    let at = actual
                        .bytes()
                        .zip(expected.bytes())
                        .position(|(a, b)| a != b)
                        .unwrap_or(actual.len().min(expected.len()));
                    let context = |text: &str| {
                        let bytes = text.as_bytes();
                        String::from_utf8_lossy(
                            &bytes[at.saturating_sub(40).min(bytes.len())..(at + 60).min(bytes.len())],
                        )
                        .into_owned()
                    };
                    push(
                        &mut diffs,
                        format!(
                            "program {kind}:{name} differs near byte {at}: image `{}` vs vanilla `{}`",
                            context(&actual),
                            context(expected)
                        ),
                    );
                }
            }
        }
    }
    if checked == 0 && !fixture.programs.is_empty() {
        push(&mut diffs, "no named program of the image was compared".to_owned());
    }
    diffs
}

/// Every closure type must be a member of the live registry of its kind (the kinds are derived from field
/// names, so the registry is the independent authority). Behaviour classes are checked against the block
/// table instead.
pub fn check_types(image: &DecodedFeatureIr, fixture: &Fixture) -> Vec<String> {
    let mut diffs = Vec::new();
    for type_ref in &image.reachable_types {
        let kind = match type_ref.kind {
            TypeKind::Behavior => continue,
            other => other.as_str(),
        };
        let known = fixture
            .registries
            .get(kind)
            .is_some_and(|names| names.contains(&type_ref.name));
        if !known {
            push(
                &mut diffs,
                format!(
                    "closure type {kind}:{} is not in the vanilla {kind} registries",
                    type_ref.name
                ),
            );
        }
    }
    diffs
}
