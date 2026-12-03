//! Optional evaluation counters of the placement stage (what a differential run actually exercised).

use std::cell::Cell;

pub const MODIFIER_NAMES: [&str; 16] = [
    "biome",
    "block_predicate_filter",
    "count",
    "cuboid",
    "environment_scan",
    "height_range",
    "heightmap",
    "in_square",
    "noise_based_count",
    "noise_threshold_count",
    "offset",
    "random_chance",
    "randomly_selected",
    "rarity_filter",
    "surface_relative_threshold_filter",
    "surface_water_depth_filter",
];

pub const PREDICATE_NAMES: [&str; 13] = [
    "true",
    "all_of",
    "any_of",
    "not",
    "matching_blocks",
    "matching_block_tag",
    "matching_fluids",
    "has_sturdy_face",
    "solid",
    "replaceable",
    "inside_world_bounds",
    "would_survive",
    "volume_match",
];

/// Counters filled through shared references (`Cell`) while a chunk runs.
#[derive(Default)]
pub struct ExecStats {
    /// Applications of each modifier type and the positions they produced.
    pub modifier_calls: [Cell<u64>; 16],
    pub modifier_outputs: [Cell<u64>; 16],
    /// Evaluations of each predicate type by result.
    pub predicate_true: [Cell<u64>; 13],
    pub predicate_false: [Cell<u64>; 13],
    /// `would_survive` bodies by class kind (vegetation, mangrove propagule, sugar cane, cactus) and result.
    pub survive_true: [Cell<u64>; 5],
    pub survive_false: [Cell<u64>; 5],
}

impl ExecStats {
    pub fn bump(counter: &Cell<u64>, n: u64) {
        counter.set(counter.get() + n);
    }

    /// `(name, calls, outputs)` of every modifier type.
    pub fn modifier_rows(&self) -> Vec<(&'static str, u64, u64)> {
        (0..16)
            .map(|i| {
                (
                    MODIFIER_NAMES[i],
                    self.modifier_calls[i].get(),
                    self.modifier_outputs[i].get(),
                )
            })
            .collect()
    }

    /// `(name, true results, false results)` of every predicate type.
    pub fn predicate_rows(&self) -> Vec<(&'static str, u64, u64)> {
        (0..13)
            .map(|i| {
                (
                    PREDICATE_NAMES[i],
                    self.predicate_true[i].get(),
                    self.predicate_false[i].get(),
                )
            })
            .collect()
    }

    pub fn merge_text(&self, out: &mut String) {
        use core::fmt::Write;
        for (n, c, o) in self.modifier_rows() {
            let _ = writeln!(out, "modifier {n} {c} {o}");
        }
        for (n, t, f) in self.predicate_rows() {
            let _ = writeln!(out, "predicate {n} {t} {f}");
        }
        for (i, n) in ["vegetation", "mangrove_propagule", "sugar_cane", "cactus", "always"]
            .iter()
            .enumerate()
        {
            let _ = writeln!(
                out,
                "survive {n} {} {}",
                self.survive_true[i].get(),
                self.survive_false[i].get()
            );
        }
    }
}
