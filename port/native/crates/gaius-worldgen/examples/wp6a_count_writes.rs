//! Counts the region writes of the placed features whose name contains a pattern, per written block name, over the
//! frames of a directory (kernel in partial mode).
//!   cargo run --offline --release -p gaius-worldgen --example wp6a_count_writes -- <gfir> <frames dir> <name pattern>
use std::collections::BTreeMap;

use gaius_worldgen::features::exec::kernel::{Kernel, Mode};
use gaius_worldgen::features::exec::kernel_trace::JobEvent;
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let image = FeatureIr::decode_complete(&std::fs::read(&args[1]).unwrap()).unwrap();
    let env = ExecEnv::new(image).unwrap();
    let mut kernel = Kernel::new(&env);
    let mut paths: Vec<_> = std::fs::read_dir(&args[2])
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    paths.sort();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let (mut jobs, mut declined) = (0, 0);
    for p in paths {
        let frame = std::fs::read(&p).unwrap();
        match kernel.run(&frame, Mode::Partial, true) {
            Ok(out) => {
                jobs += 1;
                for seg in out.trace.segments.iter().filter(|s| s.name.contains(args[3].as_str())) {
                    for e in &seg.events {
                        if let JobEvent::Write(w) = e {
                            if w.flags & 0x1000 != 0 {
                                let name = &env.ir.blocks.blocks[env.states[usize::from(w.state)].block as usize].name;
                                *counts.entry(format!("{} ({})", name, seg.name)).or_default() += 1;
                            }
                        }
                    }
                }
            }
            Err(_) => declined += 1,
        }
    }
    println!("jobs {jobs} declined {declined}");
    for (k, v) in counts {
        println!("{v:8} {k}");
    }
}
