//! For every `*.fsn1` frame of a directory: the placed-feature types of its chunk's biome lists that the kernel does
//! not implement yet (the same information as `gaius-features-exec --coverage`, per frame).
//!   cargo run --offline --release -p gaius-worldgen --example wp6_frames -- <features.gfir> <frames dir>
use gaius_worldgen::features::exec::kernel::Kernel;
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
    for p in paths {
        let frame = std::fs::read(&p).unwrap();
        match kernel.missing_types(&frame) {
            Ok(m) => println!(
                "{}\t{}",
                p.file_name().unwrap().to_string_lossy(),
                m.keys().cloned().collect::<Vec<_>>().join(",")
            ),
            Err(e) => println!("{}\tERROR {e}", p.file_name().unwrap().to_string_lossy()),
        }
    }
}
