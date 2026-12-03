//! The value providers against the real vanilla classes: `port/native/golden/features/wp3/ProviderGolden.java`
//! samples every provider type with random configs (valid ranges, extremes, equal bounds, overflow) from one
//! `WorldgenRandom`; the sample values and the cumulative `next(bits)` count after each sample are chained into one
//! hash per config. A config whose sample throws in vanilla (`nextInt(bound <= 0)`) must be an `Err` at the same index.
//! Default input: the committed fixture; `GAIUS_FEATURES_PROVIDER_GOLDEN` points at a bigger dump.

use std::collections::BTreeMap;
use std::path::PathBuf;

use gaius_noise::random::RandomKind;
use gaius_worldgen::features::exec::providers::{FloatProv, GenFrame, HeightProv, IntProv, VerticalAnchor};
use gaius_worldgen::features::random::WorldgenRandom;

const PRIME: u64 = 0x100_0000_01b3;

fn fold(h: u64, v: i64) -> u64 {
    (h ^ (v as u64)).wrapping_mul(PRIME)
}

fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("GAIUS_FEATURES_PROVIDER_GOLDEN") {
        return PathBuf::from(p);
    }
    let base = match std::env::var_os("GAIUS_FEATURES_FIXTURES") {
        Some(d) => PathBuf::from(d).join("wp3"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features/wp3"),
    };
    base.join("providers.tsv")
}

fn anchor(kind: i32, v: i32) -> VerticalAnchor {
    match kind {
        0 => VerticalAnchor::Absolute(v),
        1 => VerticalAnchor::AboveBottom(v),
        2 => VerticalAnchor::BelowTop(v),
        _ => VerticalAnchor::RelativeToSeaLevel(v),
    }
}

enum Provider {
    Int(IntProv),
    Height(HeightProv, GenFrame),
    Float(FloatProv),
}

fn parse(kind: &str, p: &[i64]) -> Provider {
    let i = |k: usize| p[k] as i32;
    let f = |k: usize| f32::from_bits(p[k] as i32 as u32);
    let frame = || GenFrame {
        min_y: i(0),
        height: i(1),
        sea_level: i(2),
    };
    match kind {
        "int_constant" => Provider::Int(IntProv::Constant(i(0))),
        "int_uniform" => Provider::Int(IntProv::Uniform { min: i(0), max: i(1) }),
        "int_biased" => Provider::Int(IntProv::BiasedToBottom { min: i(0), max: i(1) }),
        "int_vbiased" => Provider::Int(IntProv::VeryBiasedToBottom { min: i(0), max: i(1) }),
        "int_clamped" => Provider::Int(IntProv::Clamped {
            source: Box::new(IntProv::Uniform { min: i(0), max: i(1) }),
            min: i(2),
            max: i(3),
        }),
        "int_clamped_normal" => Provider::Int(IntProv::ClampedNormal {
            mean: f(0),
            deviation: f(1),
            min: i(2),
            max: i(3),
        }),
        "int_trapezoid" => Provider::Int(IntProv::Trapezoid {
            min: i(0),
            max: i(1),
            plateau: i(2),
        }),
        "int_weighted" => {
            let n = i(0) as usize;
            let entries: Vec<(IntProv, i32)> = (0..n)
                .map(|k| {
                    (
                        IntProv::Uniform {
                            min: i(1 + 3 * k),
                            max: i(2 + 3 * k),
                        },
                        i(3 + 3 * k),
                    )
                })
                .collect();
            let total = entries.iter().map(|e| e.1).sum();
            Provider::Int(IntProv::WeightedList { entries, total })
        }
        "height_constant" => Provider::Height(HeightProv::Constant(anchor(i(3), i(4))), frame()),
        k @ ("height_uniform" | "height_trapezoid" | "height_biased" | "height_vbiased" | "height_weighted") => {
            let (a, b) = (anchor(i(3), i(4)), anchor(i(5), i(6)));
            let h = match k {
                "height_uniform" => HeightProv::Uniform { min: a, max: b },
                "height_trapezoid" => HeightProv::Trapezoid {
                    min: a,
                    max: b,
                    plateau: i(7),
                },
                "height_biased" => HeightProv::BiasedToBottom {
                    min: a,
                    max: b,
                    inner: i(7),
                },
                "height_vbiased" => HeightProv::VeryBiasedToBottom {
                    min: a,
                    max: b,
                    inner: i(7),
                },
                _ => HeightProv::WeightedList {
                    entries: vec![
                        (HeightProv::Uniform { min: a, max: b }, 3),
                        (HeightProv::Constant(b), 2),
                    ],
                    total: 5,
                },
            };
            Provider::Height(h, frame())
        }
        "float_uniform" => Provider::Float(FloatProv::Uniform { min: f(0), max: f(1) }),
        "float_clamped_normal" => Provider::Float(FloatProv::ClampedNormal {
            mean: f(0),
            deviation: f(1),
            min: f(2),
            max: f(3),
        }),
        "float_trapezoid" => Provider::Float(FloatProv::Trapezoid {
            min: f(0),
            max: f(1),
            plateau: f(2),
        }),
        "float_constant" => Provider::Float(FloatProv::Constant(f(0))),
        other => panic!("unknown golden kind {other}"),
    }
}

#[test]
fn providers_match_the_vanilla_classes_sample_for_sample() {
    let text = std::fs::read_to_string(path()).expect("provider golden (run run-providers.sh)");
    let mut per_kind: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new(); // configs, samples, errors
    for (lineno, line) in text.lines().enumerate() {
        let c: Vec<&str> = line.split('\t').collect();
        assert_eq!(c.len(), 7, "line {lineno}");
        let params: Vec<i64> = c[1].split(' ').map(|t| t.parse().expect("param")).collect();
        let seed: i64 = c[2].parse().unwrap();
        let samples: usize = c[3].parse().unwrap();
        let want_hash = u64::from_str_radix(c[4], 16).unwrap();
        let want_draws: i32 = c[5].parse().unwrap();
        let want_err: i64 = c[6].parse().unwrap();
        let provider = parse(c[0], &params);
        let mut r = WorldgenRandom::with_kind(RandomKind::Xoroshiro, seed);
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut err = -1i64;
        for i in 0..samples {
            let v = match &provider {
                Provider::Int(p) => p.sample(&mut r).map(i64::from),
                Provider::Height(p, f) => p.sample(&mut r, f).map(i64::from),
                Provider::Float(p) => Ok(i64::from(p.sample(&mut r).to_bits() as i32)),
            };
            match v {
                Ok(v) => h = fold(fold(h, v), i64::from(r.count())),
                Err(_) => {
                    err = i as i64;
                    break;
                }
            }
        }
        assert_eq!(err, want_err, "line {lineno} {}: error index", c[0]);
        assert_eq!(
            (h, r.count()),
            (want_hash, want_draws),
            "line {lineno} {} {}: hash/draws",
            c[0],
            c[1]
        );
        let e = per_kind.entry(c[0].to_owned()).or_default();
        e.0 += 1;
        e.1 += if err < 0 { samples as u64 } else { err as u64 };
        e.2 += u64::from(err >= 0);
    }
    for (k, (configs, samples, errors)) in &per_kind {
        eprintln!("{k:22} configs={configs:5} samples={samples:9} errorConfigs={errors}");
    }
    assert_eq!(per_kind.len(), 18, "all 18 provider kinds are covered");
}
