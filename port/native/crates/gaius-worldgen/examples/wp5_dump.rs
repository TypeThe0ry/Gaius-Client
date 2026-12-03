//! Prints the configured programs of a GFIR image as JSON lines (`name<TAB>json`), optionally only those whose
//! `type` is in the given list, plus the placed programs with their feature. WP5 tooling.
//! usage: wp5_dump <gfir.bin> [type ...]
use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::program::ProgramKind;
use gaius_worldgen::features::value::Value;

fn js(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::I32(n) => out.push_str(&n.to_string()),
        Value::I64(n) => out.push_str(&format!("{n}L")),
        Value::F32(n) => out.push_str(&format!("{n:?}f")),
        Value::F64(n) => out.push_str(&format!("{n:?}")),
        Value::Str(s) => out.push_str(&format!("{s:?}")),
        Value::List(l) => {
            out.push('[');
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                js(x, out);
            }
            out.push(']');
        }
        Value::Map(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!("{k:?}:"));
                js(x, out);
            }
            out.push('}');
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&args[1]).unwrap();
    let image = FeatureIr::decode_complete(&bytes).unwrap();
    if args.get(2).map(String::as_str) == Some("--tags") {
        for t in &image.tags.tags {
            println!("{}\t{}\t{}", t.name, t.bound, t.block_indices.len());
        }
        return;
    }
    let types: Vec<&str> = args[2..].iter().map(String::as_str).collect();
    for node in &image.programs.nodes {
        let kind = match node.kind {
            ProgramKind::Placed => "P",
            ProgramKind::Configured => "C",
        };
        let ty = match &node.value {
            Value::Map(m) => m.iter().find(|(k, _)| k == "type").and_then(|(_, v)| {
                if let Value::Str(s) = v {
                    Some(s.as_str())
                } else {
                    None
                }
            }),
            _ => None,
        };
        let t = ty.unwrap_or("-").trim_start_matches("minecraft:");
        if types.is_empty()
            || (node.kind == ProgramKind::Configured && types.contains(&t))
            || (types == ["P"] && node.kind == ProgramKind::Placed)
        {
            let mut s = String::new();
            js(&node.value, &mut s);
            println!("{kind}\t{}\t{t}\t{s}", node.name.as_deref().unwrap_or("-"));
        }
    }
}
