//! The execution environment: tables derived once from a decoded GFIR image (per-state data, tag bit sets, fluid
//! kinds, heightmap predicates, biome lookup) plus every placed program compiled to typed modifiers.

use std::collections::HashMap;
use std::sync::Arc;

use super::blockfacts::{self, flag, WorldTables};
use super::feature::{FeatureSlot, Implemented};
use super::placement::{compile_placed, PlacedProgram};
use super::survive::SurviveTags;
use super::{ExecError, Res};
use crate::features::blocks::state_flags;
use crate::features::ir::DecodedFeatureIr;
use crate::features::program::ProgramKind;
use crate::features::value::Value;

pub type StateId = u16;

/// Per-state data the placement stage reads (FBLK), flattened for cheap access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateInfo {
    /// Index into the block table.
    pub block: u32,
    pub flags: u64,
    /// 0 when the state has no fluid, otherwise `fluid_index + 1` (see [`ExecEnv::fluid_names`]).
    pub fluid: u8,
    pub fluid_amount: u8,
    /// 18 bits: face (DOWN, UP, NORTH, SOUTH, WEST, EAST) x (FULL, CENTER, RIGID), bit = face * 3 + support.
    pub sturdy: u32,
}

impl StateInfo {
    pub fn is_air(&self) -> bool {
        self.flags & state_flags::AIR != 0
    }
    pub fn replaceable(&self) -> bool {
        self.flags & state_flags::REPLACEABLE != 0
    }
    pub fn solid(&self) -> bool {
        self.flags & state_flags::SOLID != 0
    }
    pub fn liquid(&self) -> bool {
        self.flags & state_flags::LIQUID != 0
    }
    /// `BlockState.isFaceSturdy(level, pos, face)` with `SupportType.FULL`.
    pub fn face_sturdy_full(&self, face: usize) -> bool {
        self.sturdy & (1 << (face * 3)) != 0
    }
}

/// A set of blocks as a bit set over block-table indices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockSet {
    bits: Vec<u64>,
}

impl BlockSet {
    pub fn with_capacity(blocks: usize) -> Self {
        Self {
            bits: vec![0; blocks.div_ceil(64)],
        }
    }
    pub fn insert(&mut self, block: u32) {
        if let Some(w) = self.bits.get_mut(block as usize / 64) {
            *w |= 1 << (block % 64);
        }
    }
    pub fn contains(&self, block: u32) -> bool {
        self.bits
            .get(block as usize / 64)
            .is_some_and(|w| w & (1 << (block % 64)) != 0)
    }
}

/// A set of fluid types as a bit set over `fluid_index + 1` (bit 0 is "no fluid" and never set).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FluidSet(pub u64);

impl FluidSet {
    pub fn contains(self, fluid: u8) -> bool {
        fluid < 64 && self.0 & (1 << fluid) != 0
    }
}

pub struct ExecEnv {
    pub ir: DecodedFeatureIr,
    pub states: Vec<StateInfo>,
    block_ids: HashMap<String, u32>,
    tag_sets: HashMap<String, BlockSet>,
    fluid_names: Vec<String>,
    pub air: StateId,
    pub void_air: StateId,
    /// Per-state flags and heightmap predicate masks shared with the worlds built from this environment.
    pub tables: Arc<WorldTables>,
    biome_pos: HashMap<u32, u32>,
    /// Per program: ordinal among the placed programs (the bit index of `hasFeature`), or `u32::MAX`.
    placed_ordinal: Vec<u32>,
    programs: Vec<Option<Res<PlacedProgram>>>,
    /// Per placed program: the compiled feature it places (`None` for configured rows).
    features: Vec<Option<FeatureSlot>>,
    pub survive: Res<SurviveTags>,
    /// WP6 tables (default states, `canSurvive` rules, block class kinds).
    pub veg: super::veg::VegTables,
}

/// Fluid tags used by the vanilla block classes the closure needs (`FTAG` carries block tags only). Values are the
/// data-pack contents of the profile this kernel is baked for; `None` for any other tag.
fn builtin_fluid_tag(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "minecraft:water" => Some(&["minecraft:water", "minecraft:flowing_water"]),
        "minecraft:lava" => Some(&["minecraft:lava", "minecraft:flowing_lava"]),
        "minecraft:supports_sugar_cane_adjacently" => Some(&["minecraft:water", "minecraft:flowing_water"]),
        _ => None,
    }
}

impl ExecEnv {
    pub fn new(ir: DecodedFeatureIr) -> Res<Self> {
        let blocks = &ir.blocks;
        if blocks.states.len() > usize::from(u16::MAX) {
            return Err(ExecError::Registry("more than 65535 block states".into()));
        }
        let mut fluid_names: Vec<String> = Vec::new();
        let mut states = Vec::with_capacity(blocks.states.len());
        for (i, s) in blocks.states.iter().enumerate() {
            if s.global_id as usize != i {
                return Err(ExecError::Registry("block state ids are not dense".into()));
            }
            let fluid = match blocks.fluid_kind(s) {
                None => 0,
                Some(name) => {
                    let idx = match fluid_names.iter().position(|n| n == name) {
                        Some(p) => p,
                        None => {
                            fluid_names.push(name.to_owned());
                            fluid_names.len() - 1
                        }
                    };
                    if idx >= 63 {
                        return Err(ExecError::Registry("too many fluid kinds".into()));
                    }
                    (idx + 1) as u8
                }
            };
            states.push(StateInfo {
                block: s.block_index,
                flags: s.flags,
                fluid,
                fluid_amount: s.fluid_level,
                sturdy: s.sturdy_mask,
            });
        }
        let block_ids: HashMap<String, u32> = blocks
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.name.clone(), i as u32))
            .collect();
        let default_state_of = |name: &str| -> Res<StateId> {
            let bi = *block_ids
                .get(name)
                .ok_or_else(|| ExecError::Registry(format!("block {name} missing from the image")))?;
            // air blocks have no properties, so exactly one state
            states
                .iter()
                .position(|s| s.block == bi)
                .map(|p| p as StateId)
                .ok_or_else(|| ExecError::Registry(format!("block {name} has no state")))
        };
        let air = default_state_of("minecraft:air")?;
        let void_air = default_state_of("minecraft:void_air")?;

        let mut tag_sets = HashMap::new();
        for t in &ir.tags.tags {
            if !t.bound {
                continue;
            }
            let mut set = BlockSet::with_capacity(blocks.blocks.len());
            for &b in &t.block_indices {
                set.insert(b);
            }
            tag_sets.insert(t.name.clone(), set);
        }
        let hm_masks: Option<Vec<u8>> = match (
            tag_sets.get("minecraft:blocks_motion_in_heightmap"),
            tag_sets.get("minecraft:blocks_motion_in_heightmap_no_leaves"),
        ) {
            (Some(motion), Some(no_leaves)) => Some(
                states
                    .iter()
                    .map(|s| {
                        let fluid = s.fluid != 0;
                        let m = motion.contains(s.block);
                        let n = no_leaves.contains(s.block);
                        (if s.is_air() { 0 } else { 0b11 })
                            | if m { 0b1100 } else { 0 }
                            | if m || fluid { 0b1_0000 } else { 0 }
                            | if n || fluid { 0b10_0000 } else { 0 }
                    })
                    .collect(),
            ),
            _ => None,
        };
        let biome_pos = ir
            .biomes
            .biomes
            .iter()
            .enumerate()
            .map(|(i, b)| (b.global_id, i as u32))
            .collect();
        let mut placed_ordinal = vec![u32::MAX; ir.programs.nodes.len()];
        let mut next = 0u32;
        for (i, node) in ir.programs.nodes.iter().enumerate() {
            if node.kind == ProgramKind::Placed {
                placed_ordinal[i] = next;
                next += 1;
            }
        }
        let mut env = Self {
            ir,
            states,
            block_ids,
            tag_sets,
            fluid_names,
            air,
            void_air,
            tables: Arc::new(WorldTables {
                flags: Vec::new(),
                hm_masks,
                air,
                void_air,
            }),
            biome_pos,
            placed_ordinal,
            programs: Vec::new(),
            features: Vec::new(),
            survive: Err(ExecError::Registry("survive tags not resolved".into())),
            veg: super::veg::VegTables::default(),
        };
        env.tables = Arc::new(env.build_tables()?);
        env.survive = SurviveTags::resolve(&env);
        env.veg = super::veg::VegTables::build(&env);
        let mut programs = Vec::with_capacity(env.ir.programs.nodes.len());
        for node in &env.ir.programs.nodes {
            programs.push(match node.kind {
                ProgramKind::Placed => Some(compile_placed(&env, &node.value)),
                ProgramKind::Configured => None,
            });
        }
        env.programs = programs;
        let configured: HashMap<&str, usize> = env
            .ir
            .programs
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.kind == ProgramKind::Configured)
            .filter_map(|(i, n)| n.name.as_deref().map(|name| (name, i)))
            .collect();
        let mut features = Vec::with_capacity(env.ir.programs.nodes.len());
        for node in &env.ir.programs.nodes {
            features.push(match node.kind {
                ProgramKind::Configured => None,
                ProgramKind::Placed => Some(env.feature_slot_of(&configured, &node.value)),
            });
        }
        env.features = features;
        Ok(env)
    }

    /// The per-state flag table and the heightmap masks, rebuilt from the decoded image.
    fn build_tables(&self) -> Res<WorldTables> {
        let blocks = &self.ir.blocks;
        let named = |list: &[&str]| -> Vec<bool> {
            let mut set = vec![false; blocks.blocks.len()];
            for name in list {
                if let Some(i) = blocks.block_index(name) {
                    set[i] = true;
                }
            }
            set
        };
        let poi_always = named(blockfacts::ALWAYS_POI_BLOCKS);
        let (poi, post_self, post_above) = (
            named(blockfacts::POI_BLOCKS),
            named(blockfacts::POST_PROCESS_SELF),
            named(blockfacts::POST_PROCESS_ABOVE),
        );
        let flags = self
            .states
            .iter()
            .map(|s| {
                let b = s.block as usize;
                let mut f = 0u8;
                if s.is_air() {
                    f |= flag::AIR;
                }
                if s.flags & state_flags::HAS_BLOCK_ENTITY != 0 {
                    f |= flag::BLOCK_ENTITY;
                }
                if poi.get(b).copied().unwrap_or(false) {
                    f |= flag::POI_BLOCK;
                }
                if poi_always.get(b).copied().unwrap_or(false) {
                    f |= flag::POI_ALWAYS;
                }
                if post_self.get(b).copied().unwrap_or(false) {
                    f |= flag::POST_SELF;
                }
                if post_above.get(b).copied().unwrap_or(false) {
                    f |= flag::POST_ABOVE;
                }
                f
            })
            .collect();
        Ok(WorldTables {
            flags,
            hm_masks: self.tables.hm_masks.clone(),
            air: self.air,
            void_air: self.void_air,
        })
    }

    /// `Block.defaultBlockState()` for the blocks the kernel can name safely: a block without properties has one
    /// state; a block with properties needs an entry of [`blockfacts::DEFAULT_PROPERTIES`] that lists every property.
    pub fn default_state(&self, block: u32) -> Res<StateId> {
        let blocks = &self.ir.blocks;
        let b = blocks
            .blocks
            .get(block as usize)
            .ok_or_else(|| ExecError::Registry(format!("block index {block}")))?;
        if let Some(Some(d)) = self.veg.defaults.get(block as usize) {
            return Ok(*d);
        }
        let id = if b.properties.is_empty() {
            blocks.state_id(block as usize, &[])
        } else {
            let (_, props) = blockfacts::DEFAULT_PROPERTIES
                .iter()
                .find(|(n, _)| *n == b.name)
                .ok_or_else(|| ExecError::Unsupported(format!("default state of {}", b.name)))?;
            blocks.state_id(block as usize, props)
        };
        id.and_then(|g| StateId::try_from(g).ok())
            .ok_or_else(|| ExecError::Registry(format!("default state of {} is not in the image", b.name)))
    }

    /// `BlockState.CODEC`: a bare block name is the default state; `{id, properties}` applies the listed property
    /// values to it. The codec is lenient (`lenientOptionalFieldOf("properties")` over per-property optional fields): a
    /// `properties` value that is not a map, a property the block does not have, and a value that is not one of the
    /// property's values are ignored and leave the default; unknown fields of the record are ignored too.
    pub fn state_from_value(&self, value: &Value) -> Res<StateId> {
        let blocks = &self.ir.blocks;
        let (block, props): (u32, Vec<(&str, &str)>) = match value {
            Value::Str(name) => (self.block_index(name)?, Vec::new()),
            Value::Map(fields) => {
                let mut id = None;
                let mut props = Vec::new();
                for (k, v) in fields {
                    match (k.as_str(), v) {
                        ("id", Value::Str(n)) => id = Some(n.as_str()),
                        ("properties", Value::Map(p)) => {
                            for (pk, pv) in p {
                                if let Value::Str(s) = pv {
                                    props.push((pk.as_str(), s.as_str()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let id = id.ok_or_else(|| ExecError::Config("block state without id".into()))?;
                (self.block_index(id)?, props)
            }
            _ => return Err(ExecError::Config("expected a block state".into())),
        };
        let mut state = self.default_state(block)?;
        for (name, v) in props {
            if let Some(next) = blocks
                .set_value(usize::from(state), name, v)
                .and_then(|g| StateId::try_from(g).ok())
            {
                state = next;
            }
        }
        Ok(state)
    }

    /// Resolves and compiles the feature a placed program refers to (a registry name or an inline tree).
    fn feature_slot_of(&self, configured: &HashMap<&str, usize>, placed: &Value) -> FeatureSlot {
        let Value::Map(fields) = placed else {
            return FeatureSlot::Broken(ExecError::Config("placed feature is not a map".into()));
        };
        match fields.iter().find(|(k, _)| k == "feature").map(|(_, v)| v) {
            Some(Value::Str(name)) => match configured.get(name.as_str()) {
                Some(&i) => FeatureSlot::compile(self, &self.ir.programs.nodes[i].value),
                None => FeatureSlot::Broken(ExecError::Registry(format!(
                    "configured feature {name} is not in the image"
                ))),
            },
            Some(inline @ Value::Map(_)) => FeatureSlot::compile(self, inline),
            _ => FeatureSlot::Broken(ExecError::Config("placed feature without a feature".into())),
        }
    }

    /// Turns every implemented feature whose type is not in `keep` into a missing one. The committed WP4 fixture diffs
    /// were produced by the JVM with exactly the four WP4 types executing; the tests that replay them restrict the
    /// environment the same way, so that later feature types do not invalidate the reference diffs.
    pub fn retain_feature_types(&mut self, keep: &[&str]) {
        for slot in self.features.iter_mut().flatten() {
            // a vegetation (WP6) feature is matched as `veg:<type>` so that it never collides with a same-named sculk one
            let missing = match slot {
                FeatureSlot::Implemented(Implemented::Veg(v)) => {
                    let name = format!("veg:{}", v.type_name());
                    (!keep.contains(&name.as_str())).then(|| v.type_name().to_owned())
                }
                FeatureSlot::Implemented(f) if !keep.contains(&f.type_name()) => Some(f.type_name().to_owned()),
                _ => None,
            };
            if let Some(ty) = missing {
                *slot = FeatureSlot::NotImplemented(ty);
            }
        }
    }

    /// The compiled feature of a placed program (`None` for an index that is not a placed program).
    pub fn feature(&self, program: usize) -> Option<&FeatureSlot> {
        self.features.get(program).and_then(Option::as_ref)
    }

    pub fn state(&self, id: StateId) -> Res<&StateInfo> {
        self.states
            .get(usize::from(id))
            .ok_or_else(|| ExecError::Snapshot(format!("unknown block state id {id}")))
    }

    pub fn fluid_names(&self) -> &[String] {
        &self.fluid_names
    }

    pub fn block_index(&self, name: &str) -> Res<u32> {
        self.block_ids
            .get(name)
            .copied()
            .ok_or_else(|| ExecError::Registry(format!("unknown block {name}")))
    }

    /// A bound block tag, `name` fully qualified (`minecraft:...`, no `#`).
    pub fn tag(&self, name: &str) -> Res<&BlockSet> {
        self.tag_sets
            .get(name)
            .ok_or_else(|| ExecError::Registry(format!("block tag {name} is not baked into the image")))
    }

    /// `HolderSet<Block>` codec: `"#tag"`, `"block"` or a list of block names.
    pub fn block_set(&self, value: &Value) -> Res<BlockSet> {
        match value {
            Value::Str(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    return Ok(self.tag(tag)?.clone());
                }
                let mut set = BlockSet::with_capacity(self.ir.blocks.blocks.len());
                set.insert(self.block_index(s)?);
                Ok(set)
            }
            Value::List(items) => {
                let mut set = BlockSet::with_capacity(self.ir.blocks.blocks.len());
                for item in items {
                    match item {
                        Value::Str(s) if !s.starts_with('#') => set.insert(self.block_index(s)?),
                        _ => return Err(ExecError::Config("block list entries must be block names".into())),
                    }
                }
                Ok(set)
            }
            _ => Err(ExecError::Config("expected a block holder set".into())),
        }
    }

    /// `HolderSet<Fluid>` codec: `"#tag"`, `"fluid"` or a list of fluid names (resolved against the image's fluids).
    pub fn fluid_set(&self, value: &Value) -> Res<FluidSet> {
        let mut set = FluidSet::default();
        let add_name = |name: &str, set: &mut FluidSet| {
            // the empty fluid is bit 0; a fluid the image never uses is absent from every state and matches nothing
            if name == "minecraft:empty" {
                set.0 |= 1;
            } else if let Some(p) = self.fluid_names.iter().position(|n| n == name) {
                set.0 |= 1 << (p + 1);
            }
        };
        match value {
            Value::Str(s) => {
                if let Some(tag) = s.strip_prefix('#') {
                    let members =
                        builtin_fluid_tag(tag).ok_or_else(|| ExecError::Registry(format!("fluid tag {tag}")))?;
                    for m in members {
                        add_name(m, &mut set);
                    }
                } else {
                    add_name(s, &mut set);
                }
            }
            Value::List(items) => {
                for item in items {
                    match item {
                        Value::Str(s) if !s.starts_with('#') => add_name(s, &mut set),
                        _ => return Err(ExecError::Config("fluid list entries must be fluid names".into())),
                    }
                }
            }
            _ => return Err(ExecError::Config("expected a fluid holder set".into())),
        }
        Ok(set)
    }

    /// A built-in fluid tag as a set of fluid kinds (`#minecraft:water`, `#minecraft:lava`, ...).
    pub fn fluid_tag(&self, name: &str) -> Res<FluidSet> {
        self.fluid_set(&Value::Str(format!("#{name}")))
    }

    pub fn biome_index(&self, global_id: u32) -> Option<u32> {
        self.biome_pos.get(&global_id).copied()
    }

    /// `BiomeGenerationSettings.hasFeature(placed)` for the biome with this global id.
    pub fn biome_has_feature(&self, biome_global_id: u32, program: usize) -> Res<bool> {
        let bi = self
            .biome_index(biome_global_id)
            .ok_or_else(|| ExecError::Registry(format!("biome {biome_global_id} is not in FBIO")))?;
        let ordinal = *self
            .placed_ordinal
            .get(program)
            .filter(|&&o| o != u32::MAX)
            .ok_or_else(|| ExecError::Registry(format!("program {program} is not a placed feature")))?;
        self.ir
            .biomes
            .has_feature(bi as usize, ordinal as usize)
            .ok_or_else(|| ExecError::Registry("hasFeature bit outside the bit set".into()))
    }

    /// The compiled placed program, or the reason it cannot be executed.
    pub fn program(&self, index: usize) -> Res<&PlacedProgram> {
        match self.programs.get(index) {
            Some(Some(Ok(p))) => Ok(p),
            Some(Some(Err(e))) => Err(e.clone()),
            _ => Err(ExecError::Registry(format!("program {index} is not a placed feature"))),
        }
    }

    pub fn program_name(&self, index: usize) -> &str {
        self.ir
            .programs
            .nodes
            .get(index)
            .and_then(|n| n.name.as_deref())
            .unwrap_or("?")
    }

    /// Indices of the placed programs that failed to compile, with the reason.
    pub fn uncompiled(&self) -> Vec<(usize, ExecError)> {
        self.programs
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match p {
                Some(Err(e)) => Some((i, e.clone())),
                _ => None,
            })
            .collect()
    }

    /// Resolves a `BlockState` value (`"minecraft:name"` = default state, or `{Name, Properties}`) to its block
    /// and explicitly given property values.
    pub fn block_state_ref(&self, value: &Value) -> Res<(u32, Vec<(String, String)>)> {
        match value {
            Value::Str(name) => Ok((self.block_index(name)?, Vec::new())),
            Value::Map(fields) => {
                let name = match fields.iter().find(|(k, _)| k == "Name") {
                    Some((_, Value::Str(n))) => n,
                    _ => return Err(ExecError::Config("block state without Name".into())),
                };
                let mut props = Vec::new();
                if let Some((_, Value::Map(p))) = fields.iter().find(|(k, _)| k == "Properties") {
                    for (k, v) in p {
                        match v {
                            Value::Str(s) => props.push((k.clone(), s.clone())),
                            _ => return Err(ExecError::Config("block state property value".into())),
                        }
                    }
                }
                Ok((self.block_index(name)?, props))
            }
            _ => Err(ExecError::Config("expected a block state".into())),
        }
    }
}
