use gaius_worldgen::features::fdlibm;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::PathBuf;

fn read_u32(reader: &mut impl Read) -> u32 {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes).unwrap();
    u32::from_be_bytes(bytes)
}

fn read_u64(reader: &mut impl Read) -> u64 {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes).unwrap();
    u64::from_be_bytes(bytes)
}

fn compare_unary(reader: &mut impl Read, name: &str, count: u32, function: fn(f64) -> f64) -> u64 {
    let mut mismatches = 0u64;
    for sample in 0..count {
        let input = f64::from_bits(read_u64(reader));
        let expected = read_u64(reader);
        let actual = function(input).to_bits();
        if actual != expected {
            mismatches += 1;
            if mismatches == 1 {
                eprintln!(
                    "first {name} mismatch at sample {sample}, input={input:?}, actual={actual:016x}, expected={expected:016x}"
                );
            }
        }
    }
    eprintln!("{name} StrictMath mismatch count={mismatches}/{count}");
    mismatches
}

#[test]
fn fdlibm_matches_strictmath_fixture() {
    let path = match std::env::var_os("GAIUS_FEATURES_STRICTMATH_FIXTURE") {
        Some(path) => PathBuf::from(path),
        None => {
            eprintln!("skipping StrictMath JVM fixture test: fixture env var is unset");
            return;
        }
    };
    let file = File::open(&path).unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    assert_eq!(read_u32(&mut reader), 0x534d_4631, "SMF1 magic");
    let _seed = read_u64(&mut reader);
    let count = read_u32(&mut reader);
    let edge_count = read_u32(&mut reader);
    assert!(count >= edge_count);
    assert_eq!(edge_count, 13);

    let sin_mismatches = compare_unary(&mut reader, "sin", count, fdlibm::sin);
    let cos_mismatches = compare_unary(&mut reader, "cos", count, fdlibm::cos);
    let mut pow_mismatches = 0u64;
    for sample in 0..count {
        let base = f64::from_bits(read_u64(&mut reader));
        let exponent = f64::from_bits(read_u64(&mut reader));
        let expected = read_u64(&mut reader);
        let actual = fdlibm::pow(base, exponent).to_bits();
        if actual != expected {
            pow_mismatches += 1;
            if pow_mismatches == 1 {
                eprintln!(
                    "first pow mismatch at sample {sample}, base={base:?}, exponent={exponent:?}, actual={actual:016x}, expected={expected:016x}"
                );
            }
        }
    }
    eprintln!("pow StrictMath mismatch count={pow_mismatches}/{count}");
    let log_mismatches = compare_unary(&mut reader, "log", count, fdlibm::log);
    let log1p_mismatches = compare_unary(&mut reader, "log1p", count, fdlibm::log1p);
    let mut trailing = [0; 1];
    assert_eq!(reader.read(&mut trailing).unwrap(), 0, "unexpected fixture trailer");
    assert_eq!(
        sin_mismatches + cos_mismatches + pow_mismatches + log_mismatches + log1p_mismatches,
        0,
        "fdlibm must bit-match StrictMath"
    );
}

#[test]
fn fdlibm_pow_matches_strictmath_fixture() {
    let path = match std::env::var_os("GAIUS_FEATURES_STRICTMATH_FIXTURE") {
        Some(path) => PathBuf::from(path),
        None => {
            eprintln!("skipping StrictMath JVM fixture test: fixture env var is unset");
            return;
        }
    };
    let file = File::open(&path).unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    assert_eq!(read_u32(&mut reader), 0x534d_4631, "SMF1 magic");
    let _seed = read_u64(&mut reader);
    let count = read_u32(&mut reader);
    let edge_count = read_u32(&mut reader);
    assert!(count >= edge_count);
    reader.seek(SeekFrom::Start(20 + u64::from(count) * 32)).unwrap();

    for sample in 0..count {
        let base = f64::from_bits(read_u64(&mut reader));
        let exponent = f64::from_bits(read_u64(&mut reader));
        let expected = read_u64(&mut reader);
        let actual = fdlibm::pow(base, exponent).to_bits();
        assert_eq!(actual, expected, "pow sample {sample}: {base:?}^{exponent:?}");
    }
}

#[test]
fn fdlibm_matches_full_range_trig_fixture() {
    let path = match std::env::var_os("GAIUS_FEATURES_STRICTMATH_FULL_RANGE_FIXTURE") {
        Some(path) => PathBuf::from(path),
        None => {
            eprintln!("skipping full-range StrictMath JVM fixture test: fixture env var is unset");
            return;
        }
    };
    let file = File::open(&path).unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    assert_eq!(read_u32(&mut reader), 0x534d_4632, "SMF2 magic");
    let _seed = read_u64(&mut reader);
    let count = read_u32(&mut reader);
    let edge_count = read_u32(&mut reader);
    assert!(
        count >= 1_000_000,
        "full-range run must cover at least one million values per function"
    );
    assert!(count >= edge_count);
    assert!(
        edge_count >= 23,
        "fixture must include explicit finite-range boundaries"
    );

    let sin_mismatches = compare_unary(&mut reader, "full-range sin", count, fdlibm::sin);
    let cos_mismatches = compare_unary(&mut reader, "full-range cos", count, fdlibm::cos);
    let mut trailing = [0; 1];
    assert_eq!(reader.read(&mut trailing).unwrap(), 0, "unexpected fixture trailer");
    assert_eq!(
        sin_mismatches + cos_mismatches,
        0,
        "fdlibm must bit-match full-range StrictMath trig"
    );
}

#[test]
fn fdlibm_matches_one_million_edge_cases_per_function() {
    let path = match std::env::var_os("GAIUS_FEATURES_STRICTMATH_EDGE_FIXTURE") {
        Some(path) => PathBuf::from(path),
        None => {
            eprintln!("skipping StrictMath edge-case JVM fixture test: fixture env var is unset");
            return;
        }
    };
    let file = File::open(&path).unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    assert_eq!(read_u32(&mut reader), 0x534d_4633, "SMF3 magic");
    let _seed = read_u64(&mut reader);
    let count = read_u32(&mut reader);
    let edge_count = read_u32(&mut reader);
    assert!(
        count >= 1_000_000,
        "edge-case run must cover at least one million values per function"
    );
    assert!(count >= edge_count);

    let mut mismatch_total = 0u64;
    for (name, function) in [
        ("edge sin", fdlibm::sin as fn(f64) -> f64),
        ("edge cos", fdlibm::cos as fn(f64) -> f64),
        ("edge log", fdlibm::log as fn(f64) -> f64),
        ("edge log1p", fdlibm::log1p as fn(f64) -> f64),
    ] {
        mismatch_total += compare_unary(&mut reader, name, count, function);
    }
    let mut pow_mismatches = 0u64;
    for sample in 0..count {
        let base = f64::from_bits(read_u64(&mut reader));
        let exponent = f64::from_bits(read_u64(&mut reader));
        let expected = read_u64(&mut reader);
        let actual = fdlibm::pow(base, exponent).to_bits();
        if actual != expected {
            pow_mismatches += 1;
            if pow_mismatches == 1 {
                eprintln!(
                    "first edge pow mismatch at sample {sample}, base={base:?}, exponent={exponent:?}, actual={actual:016x}, expected={expected:016x}"
                );
            }
        }
    }
    eprintln!("edge pow StrictMath mismatch count={pow_mismatches}/{count}");
    mismatch_total += pow_mismatches;
    let mut trailing = [0; 1];
    assert_eq!(reader.read(&mut trailing).unwrap(), 0, "unexpected fixture trailer");
    assert_eq!(mismatch_total, 0, "fdlibm must bit-match StrictMath edge cases");
}
