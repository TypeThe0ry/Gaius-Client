//! Prints the closure types (`reachable_types`) of a GFIR image that the execution registry does not list, one per line
//! (`kind<TAB>name`). WP5 tooling: shows what a world still lacks after the tree package.
//! usage: wp5_closure <gfir.bin>
use gaius_worldgen::features::coverage::{is_execution_supported, is_parse_supported};
use gaius_worldgen::features::ir::FeatureIr;

fn main() {
    let path = std::env::args().nth(1).expect("usage: wp5_closure <gfir.bin>");
    let bytes = std::fs::read(path).expect("read image");
    let ir = FeatureIr::decode_complete(&bytes).expect("decode image");
    for t in &ir.reachable_types {
        let parse = is_parse_supported(t.kind, &t.name);
        let exec = is_execution_supported(t.kind, &t.name);
        println!(
            "{}\t{}\t{}\t{}",
            t.kind.as_str(),
            t.name,
            if parse { "parse" } else { "-" },
            if exec { "exec" } else { "-" }
        );
    }
}
