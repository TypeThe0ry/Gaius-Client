//! Generic synthetic cases of the WP6 feature types against the real vanilla `Feature.place` (JVM, `FeaturesSynthCfg263`):
//! randomised variants of the real configured features plus synthetic selectors with real nested placed features, on the
//! committed frames. The committed sample is `fixtures/26.3/features/wp6/synth-<seed>.{cases,results}.tsv` (regenerate with
//! `golden/features/wp6/run-synth.sh`, then copy a sample); `GAIUS_FEATURES_FIXTURES_WP6` names a directory of larger sets
//! (`cases-<seed>.tsv` / `results-<seed>.tsv`, frames in `GAIUS_FEATURES_FRAMES`).

#[path = "wp6_synth_replay/mod.rs"]
mod replay;

use std::path::{Path, PathBuf};

use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/26.3/features")
}

fn env() -> ExecEnv {
    let bytes = std::fs::read(fixtures().join("wp3/gfir-26.3.bin")).unwrap();
    gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&bytes, "WP6 synthetic replay fixture");
    ExecEnv::new(FeatureIr::decode_complete(&bytes).unwrap()).unwrap()
}

fn run_sets(sets: &[(PathBuf, PathBuf)], frames: &[&Path]) -> replay::Report {
    let env = env();
    let mut all = replay::Report::default();
    for (cases, results) in sets {
        let r = replay::replay(
            &env,
            &std::fs::read_to_string(cases).unwrap(),
            &std::fs::read_to_string(results).unwrap(),
            frames,
        );
        for (t, s) in r.types {
            let e = all.types.entry(t).or_default();
            e.cases += s.cases;
            e.jvm_ok += s.jvm_ok;
            e.jvm_reject += s.jvm_reject;
            e.jvm_throw += s.jvm_throw;
            e.identical += s.identical;
            e.placed += s.placed;
            e.changed += s.changed;
            e.declined += s.declined;
            e.unimplemented += s.unimplemented;
            e.refused += s.refused;
            e.accepted_invalid += s.accepted_invalid;
        }
        all.mismatches.extend(r.mismatches);
        all.accepted_invalid.extend(r.accepted_invalid);
        all.declined_cases.extend(r.declined_cases);
    }
    all
}

#[test]
fn the_committed_synthetic_sample_matches_the_jvm() {
    let dir = fixtures().join("wp6");
    let mut sets = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(".cases.tsv") {
            sets.push((p.clone(), dir.join(format!("{stem}.results.tsv"))));
        }
    }
    sets.sort();
    assert!(!sets.is_empty(), "no synthetic sample under {dir:?}");
    let (wp3, wp4) = (fixtures().join("wp3"), fixtures().join("wp4"));
    let report = run_sets(&sets, &[&wp3, &wp4]);
    report.print();
    assert!(
        report.mismatches.is_empty(),
        "{:#?}",
        &report.mismatches[..report.mismatches.len().min(5)]
    );
    assert!(
        report.accepted_invalid.is_empty(),
        "{:#?}",
        &report.accepted_invalid[..report.accepted_invalid.len().min(5)]
    );
    let t = report.total();
    assert!(t.identical > 200 && t.placed > 80, "{t:?}");
    assert_eq!(
        t.declined,
        0,
        "{:#?}",
        &report.declined_cases[..report.declined_cases.len().min(5)]
    );
}

#[test]
fn the_large_synthetic_set_matches_the_jvm_when_given() {
    let (Some(dir), Some(frames)) = (
        std::env::var_os("GAIUS_FEATURES_FIXTURES_WP6"),
        std::env::var_os("GAIUS_FEATURES_FRAMES"),
    ) else {
        eprintln!("GAIUS_FEATURES_FIXTURES_WP6 / GAIUS_FEATURES_FRAMES not set: large synthetic set NOT RUN");
        return;
    };
    let dir = PathBuf::from(dir);
    let mut sets = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if let Some(seed) = name.strip_prefix("cases-").and_then(|n| n.strip_suffix(".tsv")) {
            if seed != "all" {
                sets.push((p.clone(), dir.join(format!("results-{seed}.tsv"))));
            }
        }
    }
    sets.sort();
    let frames = PathBuf::from(frames);
    let report = run_sets(&sets, &[&frames]);
    report.print();
    assert!(
        report.mismatches.is_empty(),
        "{:#?}",
        &report.mismatches[..report.mismatches.len().min(5)]
    );
    assert!(
        report.accepted_invalid.is_empty(),
        "{:#?}",
        &report.accepted_invalid[..report.accepted_invalid.len().min(5)]
    );
}

#[test]
fn vanilla_lenient_sculk_and_enclosed_air_match_full_jvm_diff() {
    let dir = fixtures().join("wp6");
    let wp4 = fixtures().join("wp4");
    let report = run_sets(
        &[(
            dir.join("audit-regressions.cases.tsv"),
            dir.join("audit-regressions.results.tsv"),
        )],
        &[&wp4],
    );
    report.print();
    assert!(report.mismatches.is_empty(), "{:?}", report.mismatches);
    assert!(report.accepted_invalid.is_empty(), "{:?}", report.accepted_invalid);
    let t = report.total();
    assert_eq!(t.cases, 4);
    assert_eq!(t.identical, 4);
    assert_eq!(t.declined, 0);
    assert_eq!(t.unimplemented, 0);
}

#[test]
fn sculk_multiface_growth_and_both_spreaders_match_real_jvm_fixtures_without_declines() {
    let dir = fixtures().join("wp6s");
    let wp3 = fixtures().join("wp3");
    let report = run_sets(
        &[(
            dir.join("multiface-growth.cases.tsv"),
            dir.join("multiface-growth.results.tsv"),
        )],
        &[&wp3],
    );
    report.print();
    assert!(report.mismatches.is_empty(), "{:#?}", report.mismatches);
    assert!(report.accepted_invalid.is_empty(), "{:#?}", report.accepted_invalid);
    let total = report.total();
    assert!(total.cases >= 1000 && total.placed > 100, "{total:?}");
    assert_eq!(total.jvm_ok, total.cases, "{total:?}");
    assert_eq!(total.identical, total.cases, "{total:?}");
    assert_eq!(total.unimplemented, 0, "{total:?}");
    assert_eq!(total.declined, 0, "{:#?}", report.declined_cases);
}
