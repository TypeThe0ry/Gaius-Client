//! Synthetic cases of the fork B features against the real vanilla classes (`FeaturesSynthB263`).
//!
//!   wp6b_synth gen   <gfir> <frames dir> <out dir> <cases per type> <rng seed> [frame names, comma separated]
//!   wp6b_synth check <gfir> <frames dir> <out dir> <java result file>
//!
//! `gen` writes `cases.txt` (`<frame> <seed> <x> <y> <z> <gval file>` for the JVM) and `types.txt` (the type of every
//! case); the JVM answers one line per case (`<index> <frame> <result|REJECT|THROWS> <draws> <sha>`); `check` replays
//! every accepted case with the kernel and compares result, draw count and the SHA-256 of the canonical diff text.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use gaius_noise::random::RandomKind;
use gaius_worldgen::features::exec::diff::canonical_text;
use gaius_worldgen::features::exec::feature::{FeatureCtx, FeatureSlot};
use gaius_worldgen::features::exec::rng::TracedRandom;
use gaius_worldgen::features::exec::world::{SnapshotWorld, WorldView};
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;
use gaius_worldgen::features::pos::BlockPos;
use gaius_worldgen::features::random::WorldgenRandom;
use gaius_worldgen::features::value::Value;

struct Xs(u64);
impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as u64) as i32
    }
    fn chance(&mut self) -> f32 {
        match self.below(6) {
            0 => 0.0,
            1 => 1.0,
            2 => 0.5,
            _ => (self.below(1001) as f32) / 1000.0,
        }
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len() as u64) as usize]
    }
}

fn s(v: &str) -> Value {
    Value::Str(v.to_owned())
}
fn map(fields: Vec<(&str, Value)>) -> Value {
    let mut f: Vec<(String, Value)> = fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    f.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    Value::Map(f)
}
fn i(v: i32) -> Value {
    Value::I32(v)
}
fn uniform(lo: i32, hi: i32) -> Value {
    map(vec![
        ("type", s("minecraft:uniform")),
        ("min_inclusive", i(lo)),
        ("max_inclusive", i(hi)),
    ])
}
fn int_prov(r: &mut Xs, lo: i32, hi: i32) -> Value {
    let a = r.range(lo, hi);
    let b = r.range(a, hi);
    if r.below(3) == 0 {
        i(a)
    } else {
        uniform(a, b)
    }
}
fn float_prov(r: &mut Xs, hi: f32) -> Value {
    match r.below(3) {
        0 => Value::F32(r.chance() * hi / 1.0f32.max(1.0)),
        1 => {
            let lo = r.chance() * hi * 0.5;
            map(vec![
                ("type", s("minecraft:uniform")),
                ("min_inclusive", Value::F32(lo)),
                ("max_exclusive", Value::F32(lo + 0.01 + r.chance() * hi * 0.4)),
            ])
        }
        _ => {
            let min = r.chance() * hi * 0.4;
            let max = min + r.chance() * hi * 0.5;
            map(vec![
                ("type", s("minecraft:clamped_normal")),
                ("mean", Value::F32((min + max) / 2.0)),
                ("deviation", Value::F32(r.chance() * 0.5)),
                ("min", Value::F32(min)),
                ("max", Value::F32(max)),
            ])
        }
    }
}
fn placed(feature: Value) -> Value {
    map(vec![("feature", feature), ("placement", Value::List(Vec::new()))])
}
fn block_feature(id: &str, props: &[(&str, &str)]) -> Value {
    let mut state = vec![("id", s(id))];
    if !props.is_empty() {
        state.push(("properties", map(props.iter().map(|(k, v)| (*k, s(v))).collect())));
    }
    placed(map(vec![
        ("type", s("minecraft:simple_block")),
        ("to_place", map(state)),
    ]))
}

fn speleothem(r: &mut Xs) -> (String, Value) {
    let (base, pointed, tag) = if r.below(4) == 0 {
        (
            "minecraft:sulfur",
            "minecraft:sulfur_spike",
            "#minecraft:sulfur_spike_replaceable_blocks",
        )
    } else {
        (
            "minecraft:dripstone_block",
            "minecraft:pointed_dripstone",
            "#minecraft:dripstone_replaceable_blocks",
        )
    };
    let mut f = vec![
        ("type", s("minecraft:speleothem")),
        ("base_block", s(base)),
        ("pointed_block", s(pointed)),
        ("replaceable_blocks", s(tag)),
    ];
    for k in [
        "chance_of_taller_generation",
        "chance_of_directional_spread",
        "chance_of_spread_radius2",
        "chance_of_spread_radius3",
    ] {
        if r.below(3) != 0 {
            f.push((k, Value::F32(r.chance())));
        }
    }
    ("speleothem".into(), map(f))
}

fn cluster(r: &mut Xs) -> (String, Value) {
    let (base, pointed, tag) = if r.below(4) == 0 {
        (
            "minecraft:sulfur",
            "minecraft:sulfur_spike",
            "#minecraft:sulfur_spike_replaceable_blocks",
        )
    } else {
        (
            "minecraft:dripstone_block",
            "minecraft:pointed_dripstone",
            "#minecraft:dripstone_replaceable_blocks",
        )
    };
    (
        "speleothem_cluster".into(),
        map(vec![
            ("type", s("minecraft:speleothem_cluster")),
            ("base_block", s(base)),
            ("pointed_block", s(pointed)),
            ("replaceable_blocks", s(tag)),
            ("floor_to_ceiling_search_range", i(r.range(1, 30))),
            ("height", int_prov(r, 1, 14)),
            ("radius", int_prov(r, 1, 8)),
            ("max_stalagmite_stalactite_height_diff", i(r.range(0, 4))),
            ("height_deviation", i(r.range(1, 6))),
            ("speleothem_block_layer_thickness", int_prov(r, 0, 4)),
            ("density", float_prov(r, 2.0)),
            ("wetness", float_prov(r, 2.0)),
            (
                "chance_of_speleothem_at_max_distance_from_center",
                Value::F32(r.chance()),
            ),
            (
                "max_distance_from_edge_affecting_chance_of_speleothem",
                i(r.range(1, 6)),
            ),
            ("max_distance_from_center_affecting_height_bias", i(r.range(1, 12))),
        ]),
    )
}

fn vegetation(r: &mut Xs) -> Value {
    match r.below(7) {
        0 => block_feature("minecraft:moss_carpet", &[]),
        1 => block_feature("minecraft:sea_pickle", &[("pickles", "2"), ("waterlogged", "false")]),
        2 => block_feature("minecraft:short_grass", &[]),
        3 => block_feature("minecraft:lily_pad", &[]),
        4 => block_feature("minecraft:azalea", &[]),
        5 => block_feature("minecraft:dandelion", &[]),
        _ => block_feature("minecraft:sea_pickle", &[("pickles", "4"), ("waterlogged", "true")]),
    }
}

fn patch(r: &mut Xs, waterlogged: bool) -> (String, Value) {
    let ty = if waterlogged {
        "waterlogged_vegetation_patch"
    } else {
        "vegetation_patch"
    };
    let ground = *r.pick(&[
        "minecraft:clay",
        "minecraft:moss_block",
        "minecraft:dirt",
        "minecraft:gravel",
    ]);
    (
        ty.into(),
        map(vec![
            ("type", s(&format!("minecraft:{ty}"))),
            (
                "replaceable",
                s(r.pick(&[
                    "#minecraft:lush_ground_replaceable",
                    "#minecraft:moss_replaceable",
                    "#minecraft:base_stone_overworld",
                ])),
            ),
            ("ground_state", map(vec![("id", s(ground))])),
            ("vegetation_feature", vegetation(r)),
            ("surface", s(r.pick(&["floor", "ceiling"]))),
            ("depth", int_prov(r, 1, 4)),
            ("extra_bottom_block_chance", Value::F32(r.chance())),
            ("vertical_range", i(r.range(1, 9))),
            ("vegetation_chance", Value::F32(r.chance())),
            ("xz_radius", int_prov(r, 1, 6)),
            ("extra_edge_column_chance", Value::F32(r.chance())),
        ]),
    )
}

fn root(r: &mut Xs) -> (String, Value) {
    let tree = *r.pick(&[
        "minecraft:moss_block",
        "minecraft:azalea",
        "minecraft:lily_pad",
        "minecraft:oak_log",
    ]);
    let position = match r.below(3) {
        0 => map(vec![
            ("type", s("minecraft:matching_block_tag")),
            ("tag", s("minecraft:air")),
        ]),
        1 => map(vec![("type", s("minecraft:true"))]),
        _ => map(vec![
            ("type", s("minecraft:all_of")),
            (
                "predicates",
                Value::List(vec![
                    map(vec![
                        ("type", s("minecraft:matching_block_tag")),
                        ("tag", s("minecraft:air")),
                    ]),
                    map(vec![
                        ("type", s("minecraft:matching_block_tag")),
                        ("tag", s("minecraft:azalea_grows_on")),
                        ("offset", Value::List(vec![i(0), i(-1), i(0)])),
                    ]),
                ]),
            ),
        ]),
    };
    (
        "root_system".into(),
        map(vec![
            ("type", s("minecraft:root_system")),
            ("feature", block_feature(tree, &[])),
            ("required_vertical_space_for_tree", i(r.range(1, 6))),
            ("level_test_distance", i(r.range(0, 3))),
            ("max_level_deviation", i(r.range(0, 2))),
            ("root_radius", i(r.range(1, 4))),
            (
                "root_replaceable",
                s(r.pick(&["#minecraft:azalea_root_replaceable", "#minecraft:base_stone_overworld"])),
            ),
            (
                "root_state_provider",
                map(vec![(
                    "id",
                    s(r.pick(&["minecraft:rooted_dirt", "minecraft:dirt", "minecraft:clay"])),
                )]),
            ),
            ("root_placement_attempts", i(r.range(1, 30))),
            ("root_column_max_height", i(r.range(1, 40))),
            ("hanging_root_radius", i(r.range(1, 4))),
            ("hanging_roots_vertical_span", i(r.range(1, 4))),
            (
                "hanging_root_state_provider",
                map(vec![
                    ("id", s("minecraft:hanging_roots")),
                    ("properties", map(vec![("waterlogged", s("false"))])),
                ]),
            ),
            ("hanging_root_placement_attempts", i(r.range(1, 30))),
            ("allowed_vertical_water_for_tree", i(r.range(1, 3))),
            ("allowed_tree_position", position),
        ]),
    )
}

/// Corrupts one scalar of a configuration (an out-of-range number or a wrong string): vanilla's codec must reject it
/// exactly where the kernel rejects it.
fn corrupt(v: &mut Value, r: &mut Xs) {
    fn count(v: &Value) -> usize {
        1 + match v {
            Value::List(x) => x.iter().map(count).sum(),
            Value::Map(f) => f.iter().map(|(_, x)| count(x)).sum(),
            _ => 0,
        }
    }
    fn at(v: &mut Value, t: &mut usize, r: &mut Xs) -> bool {
        if *t == 0 {
            match v {
                Value::I32(n) => *n = [0, -1, 1, 129, 513, 5000, i32::MAX][r.below(7) as usize],
                Value::F32(f) => *f = [-0.5f32, 1.5, 2.5, 0.0][r.below(4) as usize],
                Value::Str(x) => *x = ["minecraft:air", "wall", "#minecraft:logs"][r.below(3) as usize].to_owned(),
                _ => return false,
            }
            return true;
        }
        *t -= 1;
        match v {
            Value::List(x) => x.iter_mut().any(|e| at(e, t, r)),
            Value::Map(f) => f.iter_mut().any(|(_, e)| at(e, t, r)),
            _ => false,
        }
    }
    for _ in 0..8 {
        let mut t = r.below(count(v) as u64) as usize;
        if at(v, &mut t, r) {
            return;
        }
    }
}

fn frame_names(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".fsn1"))
        .collect();
    v.sort();
    v
}

/// A position where the type has something to do: air next to a solid block vertically, mostly.
fn position(world: &SnapshotWorld, env: &ExecEnv, ty: &str, r: &mut Xs) -> BlockPos {
    let (cx, cz) = world.chunk();
    for _ in 0..400 {
        let p = BlockPos::new(cx * 16 + r.range(0, 15), r.range(-58, 95), cz * 16 + r.range(0, 15));
        let get = |q: BlockPos| world.state_id(q).ok().and_then(|id| env.state(id).ok().copied());
        let Some(here) = get(p) else { continue };
        if r.below(12) == 0 {
            return p;
        }
        if !(here.is_air() || here.liquid()) {
            continue;
        }
        let solid = |q: BlockPos| get(q).is_some_and(|x| !x.is_air() && !x.liquid());
        let ok = match ty {
            "speleothem" => solid(p.above()) || solid(p.below()),
            "speleothem_cluster" => {
                (1..=12).any(|d| solid(p.offset(0, d, 0))) && (1..=12).any(|d| solid(p.offset(0, -d, 0)))
            }
            "root_system" => {
                (1..=4).any(|k| {
                    solid(p.offset(0, k, 0)) && (1..=3).all(|d| get(p.offset(0, k + d, 0)).is_some_and(|x| x.is_air()))
                }) || solid(p.offset(0, -1, 0))
            }
            _ => (1..=5).any(|d| solid(p.offset(0, -d, 0))) || (1..=5).any(|d| solid(p.offset(0, d, 0))),
        };
        if ok {
            return p;
        }
    }
    BlockPos::new(cx * 16 + 8, 40, cz * 16 + 8)
}

fn load_env(path: &str) -> ExecEnv {
    ExecEnv::new(FeatureIr::decode_complete(&std::fs::read(path).unwrap()).unwrap()).unwrap()
}

fn gen(args: &[String]) {
    let env = load_env(&args[0]);
    let frames_dir = &args[1];
    let out = &args[2];
    let per_type: usize = args[3].parse().unwrap();
    let mut r = Xs(args[4].parse::<u64>().unwrap() | 1);
    let names = if args.len() > 5 {
        args[5].split(',').map(str::to_owned).collect()
    } else {
        frame_names(frames_dir)
    };
    std::fs::create_dir_all(out).unwrap();
    let (mut cases, mut types) = (String::new(), String::new());
    let mut world: Option<SnapshotWorld> = None;
    let mut index = 0usize;
    for k in 0..per_type * 6 {
        let which = k % 6;
        let frame = r.pick(&names).clone();
        let bytes = std::fs::read(format!("{frames_dir}/{frame}")).unwrap();
        match world.as_mut() {
            Some(w) => w.decode_into(&bytes, &env).unwrap(),
            None => world = Some(SnapshotWorld::decode(&bytes, &env).unwrap()),
        }
        let (ty, mut value) = match which {
            0 => speleothem(&mut r),
            1 => cluster(&mut r),
            2 => root(&mut r),
            3 => patch(&mut r, false),
            4 => patch(&mut r, true),
            _ => {
                if r.below(2) == 0 {
                    patch(&mut r, false)
                } else {
                    cluster(&mut r)
                }
            }
        };
        if r.below(10) == 0 {
            corrupt(&mut value, &mut r);
        }
        if ty == "speleothem_cluster" && r.below(3) == 0 {
            // two clusters in a row on one random source: the pending gaussian of the first is the second's first one
            let (_, second) = cluster(&mut r);
            value = Value::List(vec![value, second]);
        }
        let mut pos = position(world.as_ref().unwrap(), &env, &ty, &mut r);
        if ty == "root_system" {
            // root systems need a spot with a tree site above: try positions with the kernel until one changes the world
            // (only the choice of the position uses the kernel; the JVM decides the outcome)
            if let FeatureSlot::Implemented(f) = FeatureSlot::compile(&env, &value) {
                let untouched = SnapshotWorld::decode(&bytes, &env).unwrap().encode_diff(0).unwrap().0;
                for _ in 0..60 {
                    let w = SnapshotWorld::decode(&bytes, &env).unwrap();
                    let ctx = FeatureCtx::new(&env, &w, None);
                    let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, 1);
                    let _ = f.place(&ctx, &mut base, pos);
                    let changed = w.encode_diff(0).map(|(d, _)| d != untouched).unwrap_or(false);
                    if changed {
                        break;
                    }
                    pos = position(world.as_ref().unwrap(), &env, &ty, &mut r);
                }
            }
        }
        let file = format!("c{index}.gval");
        std::fs::write(format!("{out}/{file}"), value.encode_gval().unwrap()).unwrap();
        let seed = r.next() as i64;
        writeln!(cases, "{frame} {seed} {} {} {} {file}", pos.x, pos.y, pos.z).unwrap();
        writeln!(types, "{index} {ty}").unwrap();
        index += 1;
    }
    std::fs::write(format!("{out}/cases.txt"), cases).unwrap();
    std::fs::write(format!("{out}/types.txt"), types).unwrap();
    println!("wrote {index} cases to {out}");
}

fn check(args: &[String]) {
    let env = load_env(&args[0]);
    let frames_dir = &args[1];
    let out = &args[2];
    let java = std::fs::read_to_string(&args[3]).unwrap();
    let cases: Vec<String> = std::fs::read_to_string(format!("{out}/cases.txt"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let types: Vec<String> = std::fs::read_to_string(format!("{out}/types.txt"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let mut stat: BTreeMap<String, [usize; 8]> = BTreeMap::new();
    let mut bad = Vec::new();
    for line in java.lines() {
        let p: Vec<&str> = line.split(' ').collect();
        let idx: usize = p[0].parse().unwrap();
        let c: Vec<&str> = cases[idx].split(' ').collect();
        let ty = types[idx].split(' ').nth(1).unwrap().to_owned();
        // columns: 0 cases, 1 identical placed, 2 identical not placed, 3 both reject, 4 both throw/decline,
        //          5 declined where vanilla placed, 6 mismatch, 7 placed with blocks changed
        let st = stat.entry(ty).or_insert([0; 8]);
        st[0] += 1;
        let value = Value::decode_gval(&std::fs::read(format!("{out}/{}", c[5])).unwrap()).unwrap();
        // a list is a sequence of features on one random source
        let parts: Vec<Value> = match value {
            Value::List(items) => items,
            single => vec![single],
        };
        let slots: Vec<FeatureSlot> = parts.iter().map(|v| FeatureSlot::compile(&env, v)).collect();
        let verdict = p[2];
        if verdict == "REJECT" {
            if slots.iter().all(|x| matches!(x, FeatureSlot::Implemented(_))) {
                st[6] += 1;
                bad.push(format!(
                    "case {idx}: vanilla rejects the configuration, the kernel compiles it"
                ));
            } else {
                st[3] += 1;
            }
            continue;
        }
        let mut features = Vec::new();
        for slot in slots {
            match slot {
                FeatureSlot::Implemented(f) => features.push(f),
                other => {
                    // the kernel is stricter (a corrupted block state that vanilla's codec ignores, a state without a
                    // modelled survive rule): it declines, which is always allowed
                    st[5] += 1;
                    bad.push(
                        format!("note case {idx} {}: kernel declines at compile: {other:?}", types[idx])
                            .chars()
                            .take(300)
                            .collect(),
                    );
                    features.clear();
                    break;
                }
            }
        }
        if features.is_empty() {
            continue;
        }
        let bytes = std::fs::read(format!("{frames_dir}/{}", c[0])).unwrap();
        let world = SnapshotWorld::decode(&bytes, &env).unwrap();
        let ctx = FeatureCtx::new(&env, &world, None);
        let mut base = WorldgenRandom::with_kind(RandomKind::Xoroshiro, c[1].parse().unwrap());
        let mut random = TracedRandom::new(&mut base, false);
        let pos = BlockPos::new(c[2].parse().unwrap(), c[3].parse().unwrap(), c[4].parse().unwrap());
        let mut result: Result<String, gaius_worldgen::features::exec::ExecError> = Ok(String::new());
        let mut any_true = false;
        for (k, f) in features.iter().enumerate() {
            match f.place(&ctx, &mut random, pos) {
                Ok(b) => {
                    any_true |= b;
                    if let Ok(acc) = &mut result {
                        if k > 0 {
                            acc.push('+');
                        }
                        acc.push_str(&b.to_string());
                    }
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        if verdict == "THROWS" {
            match result {
                Err(_) => st[4] += 1,
                Ok(r) => {
                    st[6] += 1;
                    bad.push(format!("case {idx}: vanilla throws, the kernel returns {r}"));
                }
            }
            continue;
        }
        match result {
            Err(e) => {
                st[5] += 1;
                bad.push(format!(
                    "note case {idx}: kernel declines ({e}) where vanilla returns {} after {} draws",
                    p[2], p[3]
                ));
            }
            Ok(res) => {
                let draws = random.draws.draws;
                let diff = world.encode_diff(draws as i64).unwrap().0;
                let sha = gaius_worldgen::features::verify::sha256_hex(canonical_text(&diff).unwrap().as_bytes());
                if (res.clone(), draws.to_string(), sha.clone()) == (p[2].to_owned(), p[3].to_owned(), p[4].to_owned())
                {
                    if any_true {
                        st[1] += 1;
                    } else {
                        st[2] += 1;
                    }
                    // a diff that differs from the untouched frame
                    let untouched = SnapshotWorld::decode(&bytes, &env).unwrap().encode_diff(0).unwrap().0;
                    if canonical_text(&untouched).unwrap() != canonical_text(&diff).unwrap() {
                        st[7] += 1;
                    }
                } else {
                    st[6] += 1;
                    bad.push(format!(
                        "case {idx} {}: java {} {} {} vs rust {res} {draws} {sha}",
                        types[idx], p[2], p[3], p[4]
                    ));
                }
            }
        }
    }
    println!(
        "type  cases identical(placed) identical(not placed) both-reject both-throw declined mismatch changed-world"
    );
    let mut total = [0usize; 8];
    for (ty, v) in &stat {
        println!(
            "{ty:30} {:6} {:6} {:6} {:6} {:6} {:6} {:6} {:6}",
            v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]
        );
        for k in 0..8 {
            total[k] += v[k];
        }
    }
    println!(
        "TOTAL cases={} identical={} rejected={} throws={} declined={} mismatches={} changed={}",
        total[0],
        total[1] + total[2],
        total[3],
        total[4],
        total[5],
        total[6],
        total[7]
    );
    for b in bad.iter().take(40) {
        println!("{b}");
    }
    if total[6] > 0 {
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gen") => gen(&args[1..]),
        Some("check") => check(&args[1..]),
        Some("show") => println!("{:?}", Value::decode_gval(&std::fs::read(&args[1]).unwrap()).unwrap()),
        _ => eprintln!("usage: wp6b_synth gen|check ..."),
    }
}
