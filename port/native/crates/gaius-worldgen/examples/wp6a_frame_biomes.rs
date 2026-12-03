//! Prints, per `*.fsn1` frame of a directory, the names of the distinct biomes of its 3x3 chunk window.
//!   cargo run --offline --release -p gaius-worldgen --example wp6a_frame_biomes -- <features.gfir> <frames dir>
use gaius_worldgen::features::exec::world::SnapshotWorld;
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let image = FeatureIr::decode_complete(&std::fs::read(&args[1]).unwrap()).unwrap();
    let env = ExecEnv::new(image).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(&args[2])
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    paths.sort();
    for p in paths {
        let frame = std::fs::read(&p).unwrap();
        let world = SnapshotWorld::decode(&frame, &env).unwrap();
        let names: Vec<String> = world
            .distinct_biomes()
            .into_iter()
            .map(|id| {
                env.ir
                    .biomes
                    .biomes
                    .iter()
                    .find(|b| b.global_id == id)
                    .map(|b| b.name.trim_start_matches("minecraft:").to_owned())
                    .unwrap_or_else(|| id.to_string())
            })
            .collect();
        println!("{}\t{}", p.file_name().unwrap().to_string_lossy(), names.join(","));
    }
}
