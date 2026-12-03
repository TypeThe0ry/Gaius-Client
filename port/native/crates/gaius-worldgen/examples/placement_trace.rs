//! Runs the Rust placement driver over a directory of FSN1 frames and writes the probe-format trace.
//!
//! usage: placement_trace <gfir.bin> <snapshot-dir> <out.trace> [full-chunks "x,z;x,z"] [from-step] [biomes.txt]
//!
//! `biomes.txt` (optional) is the probe's zoomed-biome dump (`BCHUNK cx cz` then `B x y z id`): every listed position
//! must read the same global biome id through the Rust world view.
//!
//! The JVM side is `port/native/golden/features/wp3/run-probe.sh`; compare with `tracediff.py` after
//! `trace_steps.py` removed the steps the kernel does not run.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::Instant;

use gaius_worldgen::features::exec::world::WorldView;
use gaius_worldgen::features::exec::{run_chunk_counted, ExecEnv, ExecStats, SnapshotWorld, Trace};
use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::pos::BlockPos;

/// Per chunk: `(x, y, z, expected global biome id)` samples of the probe's zoomed-biome dump.
type BiomeSamples = BTreeMap<(i32, i32), Vec<(i32, i32, i32, u32)>>;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: placement_trace <gfir.bin> <snapshot-dir> <out.trace> [full-chunks] [from-step]");
        std::process::exit(2);
    }
    let full: Vec<(i32, i32)> = args
        .get(4)
        .map(|s| {
            s.split(';')
                .filter(|p| !p.is_empty())
                .filter_map(|p| p.split_once(','))
                .filter_map(|(x, z)| Some((x.parse().ok()?, z.parse().ok()?)))
                .collect()
        })
        .unwrap_or_default();
    let from_step: usize = args.get(5).map_or(6, |s| s.parse().expect("from-step"));
    let biome_dump: BiomeSamples = args.get(6).map_or_else(BTreeMap::new, |path| {
        let mut out: BiomeSamples = BTreeMap::new();
        let mut key = None;
        for line in std::fs::read_to_string(path).expect("biome dump").lines() {
            let t: Vec<&str> = line.split(' ').collect();
            match t.as_slice() {
                ["BCHUNK", x, z] => {
                    key = Some((x.parse().unwrap(), z.parse().unwrap()));
                    out.entry(key.unwrap()).or_default();
                }
                ["B", x, y, z, id] => out.get_mut(&key.expect("B before BCHUNK")).unwrap().push((
                    x.parse().unwrap(),
                    y.parse().unwrap(),
                    z.parse().unwrap(),
                    id.parse().unwrap(),
                )),
                _ => {}
            }
        }
        out
    });
    let (mut biome_checks, mut biome_mismatches) = (0u64, 0u64);
    let t0 = Instant::now();
    let ir = FeatureIr::decode_complete(&std::fs::read(&args[1]).expect("read gfir")).expect("decode gfir");
    let env = ExecEnv::new(ir).expect("env");
    let uncompiled = env.uncompiled();
    eprintln!(
        "env ready in {:?}; {} placed programs failed to compile",
        t0.elapsed(),
        uncompiled.len()
    );
    for (i, e) in uncompiled.iter().take(5) {
        eprintln!("  program {i} {}: {e}", env.program_name(*i));
    }
    let mut files: Vec<_> = std::fs::read_dir(&args[2])
        .expect("snapshot dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    files.sort();
    let stats = ExecStats::default();
    let mut trace = Trace::default();
    let mut applied: BTreeSet<String> = BTreeSet::new();
    let mut biomes: BTreeSet<String> = BTreeSet::new();
    let (mut applications, mut draws, mut declined) = (0u64, 0u64, 0usize);
    for f in &files {
        let bytes = std::fs::read(f).expect("read snapshot");
        let t = Instant::now();
        let world = match SnapshotWorld::decode(&bytes, &env) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("{}: decode declined: {e}", f.display());
                declined += 1;
                continue;
            }
        };
        let decode = t.elapsed();
        if let Some(list) = biome_dump.get(&world.chunk()) {
            for &(x, y, z, id) in list {
                biome_checks += 1;
                let got = world.biome(BlockPos::new(x, y, z));
                if got != Ok(id) {
                    biome_mismatches += 1;
                    if biome_mismatches <= 5 {
                        eprintln!("biome mismatch at {x} {y} {z}: rust {got:?} vs jvm {id}");
                    }
                }
            }
        }
        let t = Instant::now();
        let want_events = full.contains(&world.chunk());
        match run_chunk_counted(&env, &world, from_step, want_events, &stats) {
            Ok(run) => {
                applications += run.stats.applications;
                draws += run.stats.draws;
                eprintln!(
                    "{}: {} features, {} applications, {} draws (decode {:?}, run {:?})",
                    f.file_name().unwrap().to_string_lossy(),
                    run.stats.features,
                    run.stats.applications,
                    run.stats.draws,
                    decode,
                    t.elapsed()
                );
                for seg in &run.trace.segments {
                    if seg.applications > 0 {
                        applied.insert(seg.name.clone());
                    }
                }
                for id in world.distinct_biomes() {
                    if let Some(bi) = env.biome_index(id) {
                        biomes.insert(env.ir.biomes.biomes[bi as usize].name.clone());
                    }
                }
                trace.chunks.push(run.trace);
            }
            Err(e) => {
                eprintln!("{}: run declined: {e}", f.display());
                declined += 1;
            }
        }
    }
    // coverage side file: the top-level features of the sequence, those applied at least once, the biomes seen
    let mut cov = String::new();
    for step in &env.ir.sequence.steps {
        for slot in step.iter().flatten() {
            let _ = writeln!(cov, "slot {}", env.program_name(*slot as usize));
        }
    }
    for n in &applied {
        let _ = writeln!(cov, "applied {n}");
    }
    for b in &biomes {
        let _ = writeln!(cov, "biome {b}");
    }
    stats.merge_text(&mut cov);
    let _ = writeln!(cov, "chunks {}", trace.chunks.len());
    let _ = writeln!(cov, "applications {applications}");
    let _ = writeln!(cov, "draws {draws}");
    let _ = writeln!(cov, "declined {declined}");
    let _ = writeln!(cov, "biomeChecks {biome_checks}");
    let _ = writeln!(cov, "biomeMismatches {biome_mismatches}");
    eprintln!("biomeChecks={biome_checks} biomeMismatches={biome_mismatches}");
    std::fs::write(format!("{}.coverage", args[3]), cov).expect("write coverage");
    std::fs::write(&args[3], trace.to_text(|x, z| full.contains(&(x, z)))).expect("write trace");
    eprintln!(
        "chunks={} declined={declined} applications={applications} draws={draws}",
        trace.chunks.len()
    );
}
