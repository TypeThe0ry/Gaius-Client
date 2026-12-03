//! Block classes of the blocks named by the configured features (and the members of tags used by `random_block`).
use std::collections::{BTreeMap, BTreeSet};

use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::program::ProgramKind;
use gaius_worldgen::features::value::Value;

fn walk(v: &Value, key: &str, out: &mut BTreeSet<String>, tags: &mut BTreeSet<String>) {
    match v {
        Value::Str(s) => {
            if key != "type" && key != "tag" && key != "feature" && key != "features" && key != "default" {
                if let Some(t) = s.strip_prefix('#') {
                    if key == "blocks" {
                        tags.insert(t.to_owned());
                    }
                } else if s.starts_with("minecraft:") {
                    out.insert(s.clone());
                }
            }
        }
        Value::Map(f) => f.iter().for_each(|(k, x)| walk(x, k, out, tags)),
        Value::List(l) => l.iter().for_each(|x| walk(x, key, out, tags)),
        _ => {}
    }
}

fn main() {
    let bytes = std::fs::read(std::env::args().nth(1).unwrap()).unwrap();
    let ir = FeatureIr::decode_complete(&bytes).unwrap();
    for t in &ir.tags.tags {
        println!("TAG {} bound={} n={}", t.name, t.bound, t.block_indices.len());
    }
    let mut names = BTreeSet::new();
    let mut tags = BTreeSet::new();
    for n in &ir.programs.nodes {
        if n.kind == ProgramKind::Configured {
            walk(&n.value, "", &mut names, &mut tags);
        }
    }
    let mut classes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in &tags {
        let tag = ir
            .tags
            .tags
            .iter()
            .find(|x| x.name == format!("minecraft:{}", t.trim_start_matches("minecraft:")) || &x.name == t);
        if let Some(tag) = tag {
            for &b in &tag.block_indices {
                names.insert(ir.blocks.blocks[b as usize].name.clone());
            }
        } else {
            println!("tag {t} not found");
        }
    }
    for n in &names {
        if let Some(bi) = ir.blocks.block_index(n) {
            let b = &ir.blocks.blocks[bi];
            classes.entry(b.class_name.clone()).or_default().push(n.clone());
        }
    }
    for (c, l) in &classes {
        let row = ir.metadata.behavior_of(c);
        println!(
            "{c}\tcanSurvive={}\t{}",
            row.map(|r| r.overrides_can_survive()).unwrap_or(true),
            l.join(",")
        );
    }
}
