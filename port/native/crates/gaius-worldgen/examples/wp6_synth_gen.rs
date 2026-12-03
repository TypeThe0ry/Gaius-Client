//! Generates the case file of the generic synthetic JVM set (see `FeaturesSynthCfg263`): randomised variants of the REAL
//! configured features of the image (numbers perturbed, booleans flipped, strings/maps/lists swapped with values seen at
//! the same key in other real configurations, plus a share of out-of-range values), each at a random position of a
//! frame's 3x3 window (surface, underground, water, near the borders, a few outside).
//!
//!   wp6_synth_gen <gfir> <frames dir> <out cases> [--count N] [--seed S] [--frames K] [--types a,b,..] [--skip OFFSET] [--frames-seed S]
//!
//! Types default to every WP6 type (`veg::TYPES`) that has a configured feature in the image.
use std::collections::BTreeMap;

use gaius_worldgen::features::exec::veg::TYPES;
use gaius_worldgen::features::exec::world::WorldView;
use gaius_worldgen::features::exec::{ExecEnv, SnapshotWorld};
use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::program::ProgramKind;
use gaius_worldgen::features::value::Value;

struct Xs(u64);

impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

fn type_of(v: &Value) -> Option<&str> {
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

/// Every value of the real configurations by the key it sits under (list elements inherit the list's key).
fn collect(v: &Value, key: &str, pool: &mut BTreeMap<String, Vec<Value>>) {
    match v {
        Value::Map(f) => {
            for (k, x) in f {
                if k != "type" {
                    pool.entry(k.clone()).or_default().push(x.clone());
                }
                collect(x, k, pool);
            }
        }
        Value::List(l) => {
            for x in l {
                pool.entry(key.to_owned()).or_default().push(x.clone());
                collect(x, key, pool);
            }
        }
        _ => {}
    }
}

fn mutate(
    v: &Value,
    key: &str,
    rng: &mut Xs,
    pool: &BTreeMap<String, Vec<Value>>,
    rate: u64,
    invalid: bool,
    n: &mut usize,
) -> Value {
    let hit = key != "type" && rng.chance(rate);
    match v {
        Value::Map(f) => {
            if hit && rng.chance(25) {
                if let Some(p) = pool.get(key).filter(|p| !p.is_empty()) {
                    *n += 1;
                    return p[rng.below(p.len())].clone();
                }
            }
            let mut out: Vec<(String, Value)> = f
                .iter()
                .map(|(k, x)| (k.clone(), mutate(x, k, rng, pool, rate, invalid, n)))
                .collect();
            if hit && rng.chance(10) && out.len() > 1 {
                // drop an optional-looking key (never `type`)
                let i = rng.below(out.len());
                if out[i].0 != "type" {
                    out.remove(i);
                    *n += 1;
                }
            }
            out.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            Value::Map(out)
        }
        Value::List(l) => {
            let mut out: Vec<Value> = l.iter().map(|x| mutate(x, key, rng, pool, rate, invalid, n)).collect();
            if hit {
                *n += 1;
                match rng.below(3) {
                    0 if out.len() > 1 => {
                        let i = rng.below(out.len());
                        out.remove(i);
                    }
                    1 if !out.is_empty() => {
                        let i = rng.below(out.len());
                        let c = out[i].clone();
                        out.insert(i, c);
                    }
                    _ => {
                        if let Some(p) = pool.get(key).filter(|p| !p.is_empty()) {
                            out.push(p[rng.below(p.len())].clone());
                        }
                    }
                }
            }
            Value::List(out)
        }
        Value::I32(x) if hit => {
            *n += 1;
            if invalid && rng.chance(40) {
                return Value::I32(if rng.chance(50) {
                    -1
                } else {
                    x.saturating_mul(2).saturating_add(100).min(4096)
                });
            }
            let d = (rng.below(7) as i32) - 3;
            let y = x.saturating_add(d);
            Value::I32(if *x >= 0 { y.max(0) } else { y })
        }
        Value::F32(x) if hit => {
            *n += 1;
            let r = (rng.below(1000) as f32) / 1000.0;
            if invalid && rng.chance(30) {
                return Value::F32(-0.5 + r * 2.5);
            }
            if (0.0..=1.0).contains(x) {
                Value::F32(r)
            } else {
                Value::F32((x * (0.25 + r * 1.75)).min(64.0))
            }
        }
        Value::F64(x) if hit => {
            *n += 1;
            let r = (rng.below(1000) as f64) / 1000.0;
            Value::F64(if (0.0..=1.0).contains(x) {
                r
            } else {
                (x * (0.25 + r * 1.75)).min(64.0)
            })
        }
        Value::Bool(b) if hit => {
            *n += 1;
            Value::Bool(!b)
        }
        Value::Str(_) if hit => {
            if let Some(p) = pool.get(key).filter(|p| !p.is_empty()) {
                let c = &p[rng.below(p.len())];
                if matches!(c, Value::Str(_)) {
                    *n += 1;
                    return c.clone();
                }
            }
            v.clone()
        }
        other => other.clone(),
    }
}

/// A synthetic selector (one of the five kinds) whose nested placed features are real implemented configurations with
/// real placement lists: this is what exercises the nested placement path (`PlacedFeature.place`) with executing bodies.
fn synthetic_selector(rng: &mut Xs, bases: &[Value], placements: &[Value]) -> (String, Value) {
    let placed = |rng: &mut Xs| -> Value {
        let feature = bases[rng.below(bases.len())].clone();
        let placement = if rng.chance(50) || placements.is_empty() {
            Value::List(vec![])
        } else {
            placements[rng.below(placements.len())].clone()
        };
        Value::Map(vec![
            ("feature".to_owned(), feature),
            ("placement".to_owned(), placement),
        ])
    };
    let m = |mut f: Vec<(String, Value)>| {
        f.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        Value::Map(f)
    };
    let kind = rng.below(5);
    let n = 1 + rng.below(4);
    let (name, v) = match kind {
        0 => {
            let features: Vec<Value> = (0..n)
                .map(|_| {
                    let chance = (rng.below(1000) as f32) / 1000.0;
                    m(vec![
                        ("chance".into(), Value::F32(chance)),
                        ("feature".into(), placed(rng)),
                    ])
                })
                .collect();
            (
                "random_selector",
                m(vec![
                    ("default".into(), placed(rng)),
                    ("features".into(), Value::List(features)),
                    ("type".into(), Value::Str("minecraft:random_selector".into())),
                ]),
            )
        }
        1 => {
            let features: Vec<Value> = (0..n)
                .map(|_| {
                    m(vec![
                        ("data".into(), placed(rng)),
                        ("weight".into(), Value::I32(1 + rng.below(5) as i32)),
                    ])
                })
                .collect();
            (
                "weighted_random_selector",
                m(vec![
                    ("features".into(), Value::List(features)),
                    ("type".into(), Value::Str("minecraft:weighted_random_selector".into())),
                ]),
            )
        }
        2 => {
            let features: Vec<Value> = (0..n).map(|_| placed(rng)).collect();
            (
                "simple_random_selector",
                m(vec![
                    ("features".into(), Value::List(features)),
                    ("type".into(), Value::Str("minecraft:simple_random_selector".into())),
                ]),
            )
        }
        3 => (
            "random_boolean_selector",
            m(vec![
                ("feature_false".into(), placed(rng)),
                ("feature_true".into(), placed(rng)),
                ("type".into(), Value::Str("minecraft:random_boolean_selector".into())),
            ]),
        ),
        _ => {
            let features: Vec<Value> = (0..n).map(|_| placed(rng)).collect();
            (
                "sequence",
                m(vec![
                    ("features".into(), Value::List(features)),
                    ("type".into(), Value::Str("minecraft:sequence".into())),
                ]),
            )
        }
    };
    (name.to_owned(), v)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (gfir, frames_dir, out) = (&args[1], &args[2], &args[3]);
    let mut count = 2000usize;
    let mut seed = 1u64;
    let mut nframes = 12usize;
    let mut only: Option<Vec<String>> = None;
    let mut skip = 0usize;
    let mut frames_seed: Option<String> = None;
    let mut selectors = 30u64;
    let mut i = 4;
    while i < args.len() {
        match args[i].as_str() {
            "--count" => count = args[i + 1].parse().unwrap(),
            "--seed" => seed = args[i + 1].parse().unwrap(),
            "--frames" => nframes = args[i + 1].parse().unwrap(),
            "--selectors" => selectors = args[i + 1].parse().unwrap(),
            "--frames-seed" => frames_seed = Some(args[i + 1].clone()),
            "--skip" => skip = args[i + 1].parse().unwrap(),
            "--types" => only = Some(args[i + 1].split(',').map(str::to_owned).collect()),
            other => panic!("unknown argument {other}"),
        }
        i += 2;
    }
    let image = FeatureIr::decode_complete(&std::fs::read(gfir).unwrap()).unwrap();
    let env = ExecEnv::new(image).unwrap();
    let mut pool: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut by_type: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for n in &env.ir.programs.nodes {
        if n.kind == ProgramKind::Configured {
            collect(&n.value, "", &mut pool);
            if let Some(t) = type_of(&n.value) {
                if match &only {
                    Some(list) => list.iter().any(|x| x == t),
                    None => TYPES.contains(&t),
                } {
                    by_type.entry(t.to_owned()).or_default().push(n.value.clone());
                }
            }
        }
    }
    // implemented non-selector configurations (the nested features of the synthetic selectors) and real placement lists
    let selector_types = [
        "random_selector",
        "weighted_random_selector",
        "simple_random_selector",
        "random_boolean_selector",
        "sequence",
        "no_op",
    ];
    let mut bases: Vec<Value> = Vec::new();
    let mut placements: Vec<Value> = Vec::new();
    for n in &env.ir.programs.nodes {
        match n.kind {
            ProgramKind::Configured => {
                if let Some(t) = type_of(&n.value) {
                    if !selector_types.contains(&t)
                        && matches!(
                            gaius_worldgen::features::exec::feature::FeatureSlot::compile(&env, &n.value),
                            gaius_worldgen::features::exec::feature::FeatureSlot::Implemented(_)
                        )
                    {
                        bases.push(n.value.clone());
                    }
                }
            }
            ProgramKind::Placed => {
                if let Value::Map(f) = &n.value {
                    if let Some((_, p @ Value::List(l))) = f.iter().find(|(k, _)| k == "placement") {
                        if !l.is_empty() && l.len() <= 4 {
                            placements.push(p.clone());
                        }
                    }
                }
            }
        }
    }
    eprintln!(
        "synthetic selector bases: {}, placement lists: {}",
        bases.len(),
        placements.len()
    );
    let types: Vec<String> = by_type.keys().cloned().collect();
    eprintln!(
        "types: {}",
        types
            .iter()
            .map(|t| format!("{t}({})", by_type[t].len()))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let mut paths: Vec<_> = std::fs::read_dir(frames_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .filter(|p| match &frames_seed {
            // the biome zoom (and with it every biome read) depends on the level seed: only frames of the JVM level's seed
            Some(s) => p.file_name().is_some_and(|n| {
                n.to_string_lossy().starts_with(&format!("{s}-"))
                    || n.to_string_lossy().starts_with(&format!("chunk-{s}-"))
                    || n.to_string_lossy().starts_with(&format!("frame-{s}-"))
            }),
            None => true,
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no frames");
    let mut rng = Xs(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let step = (paths.len() / nframes.max(1)).max(1);
    let chosen: Vec<_> = paths.iter().skip(skip).step_by(step).take(nframes).cloned().collect();
    let worlds: Vec<(String, Vec<u8>, SnapshotWorld)> = chosen
        .iter()
        .map(|p| {
            let bytes = std::fs::read(p).unwrap();
            let w = SnapshotWorld::decode(&bytes, &env).unwrap();
            (p.file_name().unwrap().to_string_lossy().into_owned(), bytes, w)
        })
        .collect();
    let mut text = String::new();
    for c in 0..count {
        let mut ty = types[c % types.len()].clone();
        let base = &by_type[&ty][rng.below(by_type[&ty].len())];
        // a share of cases runs the real configuration unchanged; the others carry at least one mutation
        let mut n = 0;
        let mut v = base.clone();
        if rng.chance(selectors) && !bases.is_empty() {
            let (name, sel) = synthetic_selector(&mut rng, &bases, &placements);
            ty = name;
            v = sel;
        } else if !rng.chance(10) {
            let invalid = rng.chance(8);
            for _ in 0..4 {
                let rate = 6 + rng.below(14) as u64;
                v = mutate(base, "", &mut rng, &pool, rate, invalid, &mut n);
                if n > 0 {
                    break;
                }
                n = 0;
            }
        }
        let (name, _, world) = &worlds[rng.below(worlds.len())];
        let (cx, cz) = world.chunk();
        let (x, z) = if rng.chance(3) {
            (cx * 16 + rng.below(96) as i32 - 24, cz * 16 + rng.below(96) as i32 - 24)
        } else if rng.chance(20) {
            (cx * 16 + [-16, 31][rng.below(2)], cz * 16 + rng.below(48) as i32 - 16)
        } else {
            (cx * 16 + rng.below(48) as i32 - 16, cz * 16 + rng.below(48) as i32 - 16)
        };
        let surface = world.heightmap(2, x, z).unwrap_or(64);
        let y = match rng.below(10) {
            0..=4 => surface + rng.below(5) as i32 - 3,
            5..=6 => 62 + rng.below(8) as i32 - 5,
            7 => surface + 1,
            _ => -50 + rng.below(110) as i32,
        };
        let gval = v.encode_gval().unwrap();
        let hex: String = gval.iter().map(|b| format!("{b:02x}")).collect();
        let seed_case = (rng.next() >> 1) as i64;
        text.push_str(&format!("{name}\t{seed_case}\t{x}\t{y}\t{z}\t{hex}\t{ty}\n"));
    }
    std::fs::write(out, text).unwrap();
    eprintln!("wrote {count} cases over {} frames to {out}", worlds.len());
}
