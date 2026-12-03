//! For every named placed program of the image: the set of feature `type`s reachable from it (inline and through
//! named configured/placed references), one line `name<TAB>type,type,...`. Joined with the oracle's per-feature trace
//! statistics this shows which feature types an oracle run really exercised.
//!   cargo run --offline --release -p gaius-worldgen --example wp6c_types -- <features.gfir>
use std::collections::{BTreeMap, BTreeSet};

use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::program::ProgramKind;
use gaius_worldgen::features::value::Value;

fn walk(
    v: &Value,
    named: &BTreeMap<String, &Value>,
    seen: &mut BTreeSet<String>,
    types: &mut BTreeSet<String>,
    key: &str,
) {
    match v {
        Value::Str(s) => {
            let is_ref = matches!(
                key,
                "feature" | "features" | "default" | "feature_true" | "feature_false"
            );
            if is_ref && !s.starts_with('#') && seen.insert(s.clone()) {
                if let Some(n) = named.get(s) {
                    walk(n, named, seen, types, "");
                }
            }
        }
        Value::Map(f) => {
            for (k, x) in f {
                if k == "type" {
                    if let Value::Str(t) = x {
                        types.insert(t.trim_start_matches("minecraft:").to_owned());
                    }
                }
                walk(x, named, seen, types, k);
            }
        }
        Value::List(l) => l.iter().for_each(|x| walk(x, named, seen, types, key)),
        _ => {}
    }
}

fn main() {
    let ir = FeatureIr::decode_complete(&std::fs::read(std::env::args().nth(1).unwrap()).unwrap()).unwrap();
    let mut named: BTreeMap<String, &Value> = BTreeMap::new();
    for n in &ir.programs.nodes {
        if let Some(name) = &n.name {
            named.insert(name.clone(), &n.value);
        }
    }
    for n in &ir.programs.nodes {
        if n.kind == ProgramKind::Placed {
            if let Some(name) = &n.name {
                let mut types = BTreeSet::new();
                let mut seen = BTreeSet::new();
                walk(&n.value, &named, &mut seen, &mut types, "");
                println!("{name}\t{}", types.into_iter().collect::<Vec<_>>().join(","));
            }
        }
    }
}
