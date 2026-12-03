//! Lists the configured feature types of the real GFIR (per type: number of programs, plus how often it is nested).
//!   cargo run --offline --release -p gaius-worldgen --example wp6_histogram -- <features.gfir> [--dump <type>]
use std::collections::BTreeMap;

use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::value::Value;

fn ty(v: &Value) -> Option<&str> {
    if let Value::Map(f) = v {
        for (k, x) in f {
            if k == "type" {
                if let Value::Str(s) = x {
                    return Some(s.strip_prefix("minecraft:").unwrap_or(s));
                }
            }
        }
    }
    None
}

fn walk(
    v: &Value,
    depth: usize,
    top: &mut BTreeMap<String, usize>,
    all: &mut BTreeMap<String, usize>,
    dump: &Option<String>,
) {
    if let Some(t) = ty(v) {
        if v_is_feature(v) {
            *all.entry(t.to_owned()).or_default() += 1;
            if depth == 0 {
                *top.entry(t.to_owned()).or_default() += 1;
            }
            if dump.as_deref() == Some(t) {
                println!("{v:?}");
            }
        }
    }
    match v {
        Value::Map(f) => f.iter().for_each(|(_, x)| walk(x, depth + 1, top, all, dump)),
        Value::List(l) => l.iter().for_each(|x| walk(x, depth + 1, top, all, dump)),
        _ => {}
    }
}

fn v_is_feature(_v: &Value) -> bool {
    true
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).unwrap();
    let ir = FeatureIr::decode_complete(&bytes).unwrap();
    let dump = if args.len() > 3 && args[2] == "--dump" {
        Some(args[3].clone())
    } else {
        None
    };
    let mut top = BTreeMap::new();
    let mut all = BTreeMap::new();
    let mut placed = 0;
    for n in &ir.programs.nodes {
        if n.kind == gaius_worldgen::features::program::ProgramKind::Configured {
            walk(&n.value, 0, &mut top, &mut all, &dump);
        } else {
            placed += 1;
        }
    }
    println!(
        "placed programs {placed}; configured nodes {}",
        ir.programs.nodes.len() - placed
    );
    println!("== any `type` key (feature, provider, predicate, ...) counts, top-level configured features marked");
    for (t, c) in &all {
        println!("{t}\t{c}\t{}", top.get(t).copied().unwrap_or(0));
    }
}
