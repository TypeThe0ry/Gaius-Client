use gaius_worldgen::features::biome_noise;
use std::path::PathBuf;

fn read_u32(bytes: &[u8], cursor: &mut usize) -> u32 {
    let value = u32::from_be_bytes(bytes[*cursor..*cursor + 4].try_into().unwrap());
    *cursor += 4;
    value
}

fn read_u64(bytes: &[u8], cursor: &mut usize) -> u64 {
    let value = u64::from_be_bytes(bytes[*cursor..*cursor + 8].try_into().unwrap());
    *cursor += 8;
    value
}

#[test]
fn biome_static_noises_match_vanilla_fixture() {
    let path = match std::env::var_os("GAIUS_FEATURES_BIOME_FIXTURE") {
        Some(path) => PathBuf::from(path),
        None => match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
            Some(directory) => PathBuf::from(directory).join("biome-noise.bin"),
            None => {
                eprintln!("skipping Biome JVM fixture test: fixture env var is unset");
                return;
            }
        },
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let mut cursor = 0;
    assert_eq!(read_u32(&bytes, &mut cursor), 0x424e_5331, "BNS1 magic");
    let count = read_u32(&bytes, &mut cursor) as usize;
    assert!(count > 0, "fixture has no samples");
    assert_eq!(bytes.len(), 8 + count * 28, "fixture size matches sample count");

    for sample in 0..count {
        let x = f64::from_bits(read_u64(&bytes, &mut cursor));
        let z = f64::from_bits(read_u64(&bytes, &mut cursor));
        let expected = [
            read_u32(&bytes, &mut cursor),
            read_u32(&bytes, &mut cursor),
            read_u32(&bytes, &mut cursor),
        ];
        let actual = [
            biome_noise::temperature(x, z).to_bits(),
            biome_noise::frozen(x, z).to_bits(),
            biome_noise::information(x, z).to_bits(),
        ];
        assert_eq!(
            actual, expected,
            "Biome noise bits differ at sample {sample}, x={x:?}, z={z:?}"
        );
    }
}
