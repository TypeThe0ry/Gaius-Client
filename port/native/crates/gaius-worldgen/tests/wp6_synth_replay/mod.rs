//! Replay of the generic synthetic JVM cases (`FeaturesSynthCfg263`) against the Rust kernel. Shared by the integration
//! test `features_wp6_synth` and the example `wp6_synth_check`.
//!
//! A case file line is `frame \t seed \t x \t y \t z \t GVAL-hex \t type`; the JVM result line `index \t status \t result \t
//! draws \t sha`. Status `OK`: Rust must reproduce result, draw count and diff SHA-256, or decline (compile failure,
//! unimplemented type, `Err` while placing: counted per type, never a mismatch). `REJECT` (vanilla's codec refuses the
//! configuration) and `THROW` (vanilla's `place` throws): Rust must reject, decline or fail while placing.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

use gaius_noise::random::RandomKind;
use gaius_worldgen::features::dir::Direction;
use gaius_worldgen::features::exec::diff::canonical_text;
use gaius_worldgen::features::exec::feature::{FeatureCtx, FeatureSlot};
use gaius_worldgen::features::exec::rng::TracedRandom;
use gaius_worldgen::features::exec::sculk_ids::SculkIds;
use gaius_worldgen::features::exec::sculk_multiface::{Lvl, SAME_SPACE_SPREADER, VEIN_SPREADER};
use gaius_worldgen::features::exec::world::WorldView;
use gaius_worldgen::features::exec::{ExecEnv, SnapshotWorld};
use gaius_worldgen::features::pos::BlockPos;
use gaius_worldgen::features::random::WorldgenRandom;
use gaius_worldgen::features::value::Value;
use gaius_worldgen::features::verify::sha256_hex;

#[derive(Default, Debug, Clone)]
pub struct TypeStats {
    pub cases: usize,
    pub jvm_ok: usize,
    pub jvm_reject: usize,
    pub jvm_throw: usize,
    /// OK cases reproduced exactly.
    pub identical: usize,
    /// OK cases where the feature placed something (result true).
    pub placed: usize,
    /// OK cases whose diff is not empty (blocks changed).
    pub changed: usize,
    /// OK cases Rust declined (compile error, unimplemented type, `Err` while placing).
    pub declined: usize,
    pub unimplemented: usize,
    /// REJECT/THROW cases Rust correctly refused.
    pub refused: usize,
    /// REJECT/THROW cases Rust accepted and ran to a result.
    pub accepted_invalid: usize,
}

#[derive(Default)]
pub struct Report {
    pub types: BTreeMap<String, TypeStats>,
    pub mismatches: Vec<String>,
    pub accepted_invalid: Vec<String>,
    pub decline_reasons: BTreeMap<String, usize>,
    /// `case index, type, reason` of the OK cases Rust declined (not unimplemented ones).
    pub declined_cases: Vec<String>,
}

impl Report {
    pub fn total(&self) -> TypeStats {
        let mut t = TypeStats::default();
        for s in self.types.values() {
            t.cases += s.cases;
            t.jvm_ok += s.jvm_ok;
            t.jvm_reject += s.jvm_reject;
            t.jvm_throw += s.jvm_throw;
            t.identical += s.identical;
            t.placed += s.placed;
            t.changed += s.changed;
            t.declined += s.declined;
            t.unimplemented += s.unimplemented;
            t.refused += s.refused;
            t.accepted_invalid += s.accepted_invalid;
        }
        t
    }

    pub fn print(&self) {
        for (ty, s) in &self.types {
            println!(
                "{ty:34} cases={:6} ok={:6} reject={:5} throw={:5} identical={:6} placed={:6} changed={:6} declined={:5} unimpl={:5} refused={:5} ACCEPTED_INVALID={}",
                s.cases, s.jvm_ok, s.jvm_reject, s.jvm_throw, s.identical, s.placed, s.changed, s.declined, s.unimplemented, s.refused, s.accepted_invalid
            );
        }
        let t = self.total();
        println!(
            "TOTAL cases={} ok={} reject={} throw={} identical={} placed={} changed={} declined={} unimplemented={} refused={} accepted_invalid={} mismatches={}",
            t.cases, t.jvm_ok, t.jvm_reject, t.jvm_throw, t.identical, t.placed, t.changed, t.declined, t.unimplemented, t.refused, t.accepted_invalid, self.mismatches.len()
        );
        for (r, n) in &self.decline_reasons {
            println!("  decline {n:6} {r:.150}");
        }
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex"))
        .collect()
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Runs the feature of one case; `Err` = Rust declined.
fn run_case(
    env: &ExecEnv,
    slot: &FeatureSlot,
    frame: &[u8],
    seed: i64,
    pos: BlockPos,
    overlay: Option<&str>,
    action: Option<&str>,
) -> Result<(bool, u64, String, bool), String> {
    let f = match slot {
        FeatureSlot::Implemented(f) => f,
        FeatureSlot::NotImplemented(t) => return Err(format!("not implemented: {t}")),
        FeatureSlot::Broken(e) => return Err(format!("broken: {e}")),
    };
    let world = SnapshotWorld::decode(frame, env).map_err(|e| format!("frame: {e}"))?;
    if let Some(overlay) = overlay {
        for entry in overlay.split(';').filter(|s| !s.is_empty()) {
            let f: Vec<_> = entry.split(',').collect();
            if f.len() < 4 {
                return Err("overlay: expected x,y,z,block[,property=value...]".into());
            }
            let pos = BlockPos::new(
                f[0].parse().map_err(|_| "overlay x")?,
                f[1].parse().map_err(|_| "overlay y")?,
                f[2].parse().map_err(|_| "overlay z")?,
            );
            let mut state = env
                .default_state(env.block_index(f[3]).map_err(|e| format!("overlay block: {e}"))?)
                .map_err(|e| format!("overlay state: {e}"))?;
            for property in &f[4..] {
                let (name, value) = property
                    .split_once('=')
                    .ok_or("overlay property: expected name=value")?;
                state = gaius_worldgen::features::exec::veg::common::with_prop(env, state, name, value)
                    .ok_or_else(|| format!("overlay property: {name}={value}"))?;
            }
            world
                .region_set_block(pos, state, 2)
                .map_err(|e| format!("overlay write: {e}"))?;
        }
    }
    let ctx = FeatureCtx::new(env, &world, None);
    let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
    let mut random = TracedRandom::new(&mut base, false);
    let result = if action.is_none_or(|s| s.is_empty() || s == "growth") {
        f.place(&ctx, &mut random, pos).map_err(|e| format!("place: {e}"))?
    } else {
        let action = action.unwrap();
        let ids = SculkIds::resolve(env).map_err(|e| format!("sculk ids: {e}"))?;
        let lv = Lvl { ctx: &ctx, ids: &ids };
        let spreader = if action.starts_with("same-space-") {
            SAME_SPACE_SPREADER
        } else {
            VEIN_SPREADER
        };
        let state = world.state_id(pos).map_err(|e| format!("origin: {e}"))?;
        let dir = |name: &str| -> Result<Direction, String> {
            match name {
                "DOWN" => Ok(Direction::Down),
                "UP" => Ok(Direction::Up),
                "NORTH" => Ok(Direction::North),
                "SOUTH" => Ok(Direction::South),
                "WEST" => Ok(Direction::West),
                "EAST" => Ok(Direction::East),
                _ => Err(format!("action direction: {name}")),
            }
        };
        let parts: Vec<_> = action.split(':').collect();
        let outcome = match parts.as_slice() {
            ["same-space-all" | "vein-all"] => spreader.spread_all(&lv, &random, state, pos, true).map(|n| n > 0),
            ["same-space-random" | "vein-random", from] => spreader
                .spread_from_face_toward_random(&lv, &mut random, state, pos, dir(from)?, true)
                .map(|p| p.is_some()),
            ["same-space-toward" | "vein-toward", from, to] => spreader
                .spread_from_face_toward_direction(
                    &lv,
                    &random,
                    state,
                    env.state(state).map_err(|e| e.to_string())?,
                    pos,
                    dir(from)?,
                    dir(to)?,
                    true,
                )
                .map(|p| p.is_some()),
            _ => return Err(format!("unknown action: {action}")),
        };
        outcome.map_err(|e| format!("spread: {e}"))?
    };
    let draws = random.draws.draws;
    let diff = world
        .encode_diff(i64::try_from(draws).unwrap_or(i64::MAX))
        .map_err(|e| format!("diff: {e}"))?
        .0;
    let text = canonical_text(&diff).map_err(|e| format!("canonical: {e}"))?;
    let changed = !diff.is_empty() && world.non_empty_sections() > 0;
    Ok((result, draws, sha256_hex(text.as_bytes()), changed))
}

pub fn replay(env: &ExecEnv, cases: &str, results: &str, frames_dirs: &[&Path]) -> Report {
    let mut report = Report::default();
    let mut frames: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut compiled: BTreeMap<String, FeatureSlot> = BTreeMap::new();
    let results: Vec<Vec<&str>> = results.lines().map(|l| l.split('\t').collect()).collect();
    for (i, line) in cases.lines().enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        let r = &results[i];
        assert_eq!(r[0], i.to_string(), "result index");
        let ty = f.get(6).copied().unwrap_or("?").to_owned();
        let stats = report.types.entry(ty.clone()).or_default();
        stats.cases += 1;
        let frame = frames.entry(f[0].to_owned()).or_insert_with(|| {
            frames_dirs
                .iter()
                .find_map(|d| std::fs::read(d.join(f[0])).ok())
                .unwrap_or_else(|| panic!("frame {} not found in {frames_dirs:?}", f[0]))
        });
        let seed: i64 = f[1].parse().expect("seed");
        let pos = BlockPos::new(f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap());
        let slot = compiled
            .entry(f[5].to_owned())
            .or_insert_with(|| match Value::decode_gval(&unhex(f[5])) {
                Ok(v) => FeatureSlot::compile(env, &v),
                Err(e) => FeatureSlot::Broken(gaius_worldgen::features::exec::ExecError::Config(format!("gval: {e}"))),
            });
        let outcome = run_case(env, slot, frame, seed, pos, f.get(7).copied(), f.get(8).copied());
        match r[1] {
            "OK" => {
                stats.jvm_ok += 1;
                match outcome {
                    Ok((result, draws, sha, changed)) => {
                        let want = (r[2].to_owned(), r[3].to_owned(), r[4].to_owned());
                        let got = (result.to_string(), draws.to_string(), sha);
                        if want == got {
                            stats.identical += 1;
                            stats.placed += usize::from(result);
                            stats.changed += usize::from(changed);
                        } else {
                            report
                                .mismatches
                                .push(format!("case {i} {ty} {} {pos:?}: jvm {want:?} rust {got:?}", f[0]));
                        }
                    }
                    Err(reason) => {
                        if reason.starts_with("not implemented") {
                            stats.unimplemented += 1;
                        } else {
                            stats.declined += 1;
                            report.declined_cases.push(format!("case {i} {ty}: {reason}"));
                            let key = reason.split(':').take(2).collect::<Vec<_>>().join(":");
                            *report
                                .decline_reasons
                                .entry(format!("{ty}: {key}: {}", reason.chars().take(90).collect::<String>()))
                                .or_default() += 1;
                        }
                    }
                }
            }
            status => {
                if status == "REJECT" {
                    stats.jvm_reject += 1;
                } else {
                    stats.jvm_throw += 1;
                }
                match outcome {
                    Err(_) => stats.refused += 1,
                    Ok(_) => {
                        stats.accepted_invalid += 1;
                        report
                            .accepted_invalid
                            .push(format!("case {i} {ty} {} {pos:?}: jvm {status} {}", f[0], r[2]));
                    }
                }
            }
        }
    }
    report
}
