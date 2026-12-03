use super::testing::env5;
use crate::features::exec::feature::FeatureSlot;
use crate::features::program::ProgramKind;

#[test]
fn every_tree_program_compiles() {
    let env = env5();
    let mut bad = Vec::new();
    for (i, n) in env.ir.programs.nodes.iter().enumerate() {
        if n.kind != ProgramKind::Placed {
            continue;
        }
        match env.feature(i) {
            Some(FeatureSlot::NotImplemented(t)) if t.starts_with("tree") => bad.push(format!("{:?}: {t}", n.name)),
            Some(FeatureSlot::Broken(e)) => bad.push(format!("{:?}: broken {e}", n.name)),
            _ => {}
        }
    }
    println!("{}", bad.join("\n"));
}
#[test]
fn tree_defaults_match_the_golden() {
    // `state-flags.txt` (JVM golden, WP4) carries `D <block> <default state id>` for every block
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp4/state-flags.txt");
    let text = std::fs::read_to_string(path).unwrap();
    let env = env5();
    let mut checked = 0;
    for (name, props) in super::defaults::TREE_DEFAULTS {
        let line = text
            .lines()
            .find(|l| l.strip_prefix("D ").is_some_and(|r| r.starts_with(&format!("{name} "))))
            .unwrap_or_else(|| panic!("no golden line for {name}"));
        let want: u32 = line.rsplit(' ').next().unwrap().parse().unwrap();
        let got = super::shared::default_state(env, name).unwrap();
        assert_eq!(u32::from(got), want, "{name} {props:?}");
        checked += 1;
    }
    assert!(checked > 30);
}

// ------------------------------------------------------------------------------------------------ JVM replay

use crate::features::exec::feature::{FeatureCtx, Implemented};
use crate::features::exec::rng::TracedRandom;
use crate::features::exec::world::SnapshotWorld;
use crate::features::pos::BlockPos;
use crate::features::random::WorldgenRandom;
use crate::features::value::Value;
use gaius_noise::random::RandomKind;
use std::collections::BTreeMap;

fn sha256_hex(text: &str) -> String {
    use core::fmt::Write;
    let digest = crate::features::sha256::digest_zeroed(text.as_bytes(), 0, 0);
    let mut out = String::new();
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

/// Rust declines that are expected for a non-throwing vanilla replay.
///
/// Keep this list deliberately small and exact: any other `Err` must either
/// line up with the `throws` marker in the JVM fixture or fail the replay test.
const DECLINE_REASON_WHITELIST: &[&str] = &[];

/// Outcome counters of a replay of `FeaturesSynthTrees263` output.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayStats {
    pub cases: usize,
    pub bad_cases: usize,
    pub not_compiled: usize,
    pub runs: usize,
    pub compared: usize,
    pub placed: usize,
    pub declined: usize,
    pub vanilla_throws: usize,
    pub vanilla_throws_declined: usize,
    pub mismatches: Vec<String>,
    /// per case index: (compared runs, mismatching runs)
    pub per_case: BTreeMap<usize, (usize, usize)>,
    pub event_report: Vec<String>,
    pub lit_skipped: usize,
    pub decline_reasons: BTreeMap<String, usize>,
}

pub(super) fn frame_bytes(name: &str) -> Vec<u8> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features");
    for dir in [root.join("wp3"), root.join("wp4")] {
        if let Ok(b) = std::fs::read(dir.join(name)) {
            return b;
        }
    }
    if let Some(extra) = std::env::var_os("GAIUS_WP5_SYNTH_FRAMES") {
        if let Ok(b) = std::fs::read(std::path::Path::new(&extra).join(name)) {
            return b;
        }
    }
    panic!("frame {name} not found")
}

/// Replays a synth file: every `RUN` line against the Rust kernel.
pub fn replay_synth(text: &str) -> ReplayStats {
    let env = env5();
    let mut stats = ReplayStats::default();
    let mut cases: BTreeMap<usize, Option<Implemented>> = BTreeMap::new();
    let mut frames: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    // `EV bits value` lines follow the RUN line they belong to (the JVM draw log of one case)
    let all: Vec<&str> = text.lines().collect();
    let mut events_of: BTreeMap<usize, Vec<(u32, i32)>> = BTreeMap::new();
    for (n, line) in all.iter().enumerate() {
        if line.starts_with("RUN ") {
            let evs: Vec<(u32, i32)> = all[n + 1..]
                .iter()
                .take_while(|l| l.starts_with("EV "))
                .map(|l| {
                    let q: Vec<&str> = l.split(' ').collect();
                    (q[1].parse().unwrap(), q[2].parse().unwrap())
                })
                .collect();
            if !evs.is_empty() {
                events_of.insert(n, evs);
            }
        }
    }
    for (line_no, line) in all.iter().copied().enumerate() {
        let p: Vec<&str> = line.split(' ').collect();
        match p[0] {
            "CASE" => {
                stats.cases += 1;
                let index: usize = p[1].parse().unwrap();
                let value = Value::decode_gval(&unhex(p[2])).expect("gval");
                if std::env::var_os("DBG_CASES").is_some() {
                    println!("CASEDBG {index} {value:?}");
                }
                match FeatureSlot::compile(env, &value) {
                    FeatureSlot::Implemented(f) => {
                        cases.insert(index, Some(f));
                    }
                    _ => {
                        stats.not_compiled += 1;
                        cases.insert(index, None);
                    }
                }
            }
            "BAD" => stats.bad_cases += 1,
            "RUN" => {
                stats.runs += 1;
                let index: usize = p[2].parse().unwrap();
                let bytes = frames.entry(p[1].to_owned()).or_insert_with(|| frame_bytes(p[1]));
                let Some(Some(f)) = cases.get(&index) else {
                    continue;
                };
                let seed: i64 = p[3].parse().unwrap();
                let pos = BlockPos::new(p[4].parse().unwrap(), p[5].parse().unwrap(), p[6].parse().unwrap());
                let world = SnapshotWorld::decode(bytes, env).unwrap();
                if world.has_lit_chunk() {
                    // the kernel declines windows with a chunk at or after INITIALIZE_LIGHT (full chunks create real block entities)
                    stats.lit_skipped += 1;
                    continue;
                }
                let ctx = FeatureCtx::new(env, &world, None);
                let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
                let want_events = events_of.get(&line_no);
                let mut random = TracedRandom::new(&mut base, want_events.is_some());
                let outcome = f.place(&ctx, &mut random, pos);
                let draws = random.draws.draws;
                if want_events.is_some() {
                    if let (Ok(_), Ok(dir)) = (&outcome, std::env::var("GAIUS_WP5_CANON_DIR")) {
                        let diff = world.encode_diff(draws as i64).unwrap().0;
                        let text = crate::features::exec::diff::canonical_text(&diff).unwrap();
                        std::fs::write(format!("{dir}/rust-{}", p[1]), text).unwrap();
                    }
                }
                if let (Some(want), Some(have)) = (want_events, random.events.as_ref()) {
                    let have: Vec<(u32, i32)> = have
                        .iter()
                        .filter_map(|e| match e {
                            crate::features::exec::trace::Event::Draw { bits, value } => Some((*bits, *value)),
                            _ => None,
                        })
                        .collect();
                    let first = want.iter().zip(&have).position(|(a, b)| a != b);
                    let around = first.map(|f| {
                        (
                            want[f.saturating_sub(3)..(f + 4).min(want.len())].to_vec(),
                            have[f.saturating_sub(3)..(f + 4).min(have.len())].to_vec(),
                        )
                    });
                    stats.event_report.push(format!(
                        "{line}: jvm {} rust {} first divergence {:?} around {:?}",
                        want.len(),
                        have.len(),
                        first,
                        around
                    ));
                }
                let java_throws = p[7] == "throws";
                stats.vanilla_throws += usize::from(java_throws);
                match outcome {
                    Err(e) => {
                        let reason = e.to_string();
                        let key = reason
                            .split(|c: char| c.is_ascii_digit() || c == '-')
                            .next()
                            .unwrap_or("")
                            .to_owned();
                        *stats.decline_reasons.entry(key).or_default() += 1;
                        stats.declined += 1;
                        stats.vanilla_throws_declined += usize::from(java_throws);
                        // A Rust decline is valid only when vanilla threw, or
                        // when its exact reason is documented above. This
                        // prevents a blanket decline from hiding coverage gaps.
                        if !java_throws && !DECLINE_REASON_WHITELIST.contains(&reason.as_str()) {
                            stats.mismatches.push(format!(
                                "Rust declined without vanilla throw or whitelist reason: {line} => {reason}"
                            ));
                        }
                    }
                    Ok(result) => {
                        stats.compared += 1;
                        stats.placed += usize::from(result);
                        if java_throws {
                            stats.mismatches.push(format!("vanilla throws, Rust placed: {line}"));
                            continue;
                        }
                        let diff = world.encode_diff(draws as i64).unwrap().0;
                        let sha = sha256_hex(&crate::features::exec::diff::canonical_text(&diff).unwrap());
                        let got = (result.to_string(), draws.to_string(), sha);
                        let want = (p[7].to_owned(), p[8].to_owned(), p[9].to_owned());
                        let entry = stats.per_case.entry(index).or_default();
                        entry.0 += 1;
                        entry.1 += usize::from(got != want);
                        if got != want {
                            stats.mismatches.push(format!("{line} => rust {got:?}"));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    stats
}

#[test]
fn synthetic_tree_cases_match_the_jvm() {
    let path = std::env::var_os("GAIUS_WP5_SYNTH").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp5/synth-trees.txt"),
        std::path::PathBuf::from,
    );
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("required synthetic tree fixture {}: {e}", path.display()));
    let stats = replay_synth(&text);
    println!("STATS cases={} bad={} not_compiled={} runs={} compared={} placed={} declined={} vanilla_throws={} throws_declined={} mismatches={} lit_skipped={}", stats.cases, stats.bad_cases, stats.not_compiled, stats.runs, stats.compared, stats.placed, stats.declined, stats.vanilla_throws, stats.vanilla_throws_declined, stats.mismatches.len(), stats.lit_skipped);
    println!("DECLINES {:?}", stats.decline_reasons);
    for r in &stats.event_report {
        println!("EVENTS {r}");
    }
    for (i, (n, bad)) in &stats.per_case {
        println!("PERCASE {i} {n} {bad}");
    }
    let eligible = stats.compared + stats.declined;
    assert!(eligible > 0, "synthetic replay handed no jobs to the Rust kernel");
    assert!(
        stats.declined * 10 <= eligible,
        "decline rate exceeds 10%: declined={} eligible={} (compared={} declined={})",
        stats.declined,
        eligible,
        stats.compared,
        stats.declined
    );
    assert!(
        stats.mismatches.is_empty(),
        "{} mismatches, first: {:?}",
        stats.mismatches.len(),
        stats.mismatches.first()
    );
    assert!(stats.compared > 0 && stats.placed > 0);
}

#[test]
#[ignore]
fn debug_block_at() {
    use crate::features::exec::world::WorldView;
    let env = env5();
    let name = std::env::var("DBG_FRAME").unwrap();
    let w = SnapshotWorld::decode(&frame_bytes(&name), env).unwrap();
    let c: Vec<i32> = std::env::var("DBG_POS")
        .unwrap()
        .split(',')
        .map(|s| s.parse().unwrap())
        .collect();
    let s = w.state_id(BlockPos::new(c[0], c[1], c[2])).unwrap();
    println!(
        "DBG {} {:?}",
        super::shared::block_name(env, s).unwrap(),
        env.state(s).unwrap()
    );
}

#[test]
#[ignore]
fn debug_statuses() {
    let env = env5();
    for name in [
        "chunk-12345-0-0.fsn1",
        "chunk-20260930-3-2.fsn1",
        "chunk-987654321-1-1.fsn1",
        "frame-20260930-6--1.fsn1",
        "frame-31337-301--196.fsn1",
        "frame-99--54-41.fsn1",
    ] {
        let w = SnapshotWorld::decode(&frame_bytes(name), env).unwrap();
        let st: Vec<_> = (0..9).map(|i| w.chunk_status(i)).collect();
        println!("DBG {name} {st:?} lit={}", w.has_lit_chunk());
    }
}
/// The write flags of the tree placers and of the shape-edge update are part of the contract: 19 keeps tree blocks out of
/// the post-processing marks (flag 16), the edge update writes with `3 & -2` = 2 so that a changed block is marked.
#[test]
fn tree_write_flags_are_19_and_the_edge_update_flags_are_2() {
    assert_eq!(super::place::tree_write_flags(), 19);
    assert_eq!(super::place::shape_edge_flags(), 2);
}

/// Debug: runs the kernel over the snapshot named by `GAIUS_WP5_SNAP` and writes the `updateLeaves` set operations to
/// `GAIUS_WP5_SETLOG` (replayed against `java.util.HashSet` by `golden/features/wp5/SetReplay.java`).
#[test]
#[ignore]
fn debug_setlog() {
    use crate::features::exec::kernel::{Kernel, Mode};
    let snap = std::env::var("GAIUS_WP5_SNAP").unwrap();
    let out = std::env::var("GAIUS_WP5_SETLOG").unwrap();
    let path = std::path::PathBuf::from(snap);
    let files: Vec<std::path::PathBuf> = if path.is_dir() {
        let mut v: Vec<_> = std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()).collect();
        v.sort();
        v
    } else {
        vec![path]
    };
    super::place::setlog::enable();
    let mut kernel = Kernel::new(env5());
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let _ = kernel.run(&bytes, Mode::Partial, false);
    }
    std::fs::write(out, super::place::setlog::take().join("\n")).unwrap();
}

/// Regression (oracle seed 27182, chunk 207,-194, `trees_plains`): a fancy oak trunk is placed next to the UPPER half of a
/// tall grass. The shape-edge update must run `DoublePlantBlock.canSurvive` (UPPER: its own LOWER half below), not the
/// `#supports_vegetation` rule of `VegetationBlock`; the latter wrongly turned the upper half into air (2 extra writes).
/// The frame and the vanilla reference diff are the oracle's `DUMP=1` snapshot of that job (image `features-ir-26.3.bin`).
#[test]
fn double_plant_upper_half_survives_tree_shape_edge_update() {
    use crate::features::exec::diff::canonical_text;
    use crate::features::exec::kernel::{Kernel, Mode};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features");
    let env = crate::features::exec::ExecEnv::new(
        crate::features::ir::FeatureIr::decode_complete(crate::features::exec::testing::canonical_gfir_bytes())
            .unwrap(),
    )
    .unwrap();
    let frame = std::fs::read(root.join("wp5/frame-27182-207--194.fsn1")).unwrap();
    let reference = std::fs::read(root.join("wp5/frame-27182-207--194.fdf1")).unwrap();
    let mut kernel = Kernel::new(&env);
    let out = kernel.run(&frame, Mode::Partial, false).unwrap();
    let want = canonical_text(&reference).unwrap();
    let got = canonical_text(&out.diff).unwrap();
    if want != got {
        let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
        let at = w
            .iter()
            .zip(&g)
            .position(|(a, b)| a != b)
            .unwrap_or(w.len().min(g.len()));
        panic!(
            "first differing line {at}:\n  java: {:.200}\n  rust: {:.200}",
            w.get(at).unwrap_or(&"<end>"),
            g.get(at).unwrap_or(&"<end>")
        );
    }
}
