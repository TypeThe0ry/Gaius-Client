//! `gaius-features-exec`: the FEATURES write-stage kernel as a process, speaking the frames of the JVM handoff
//! (`FeaturesExecKernel263`): per job a `u32` little-endian length and an `FSN1` frame on stdin, and on stdout a `u32`
//! length and the `FDF1` diff (length 0 = the chunk is declined and the Java suffix runs).
//!
//! ```text
//! gaius-features-exec --profile <profile> --gfir <image> [--mode strict|partial] [--check-heightmaps] [--trace <file>] [--full "x,z;x,z"]
//! gaius-features-exec --profile <profile> --gfir <image> --print-skip        # placed features without a Rust body
//! gaius-features-exec --profile <profile> --gfir <image> --bench <dir> [--repeat N] [--mode ...] [--diff-dir <dir>]
//!                                    # time every `*.fsn1` frame of <dir>, optionally keeping the diff of the first round
//! ```
//!
//! A summary line (`FEATURES_EXEC ...`) goes to stderr when stdin closes.

use std::io::{BufReader, BufWriter, Read, Write};

use gaius_worldgen::features::exec::kernel::{Kernel, Mode};
use gaius_worldgen::features::exec::ExecEnv;
use gaius_worldgen::features::ir::FeatureIr;

struct Options {
    profile: String,
    gfir: String,
    mode: Mode,
    check_heightmaps: bool,
    check_diff: bool,
    trace: Option<String>,
    full: Vec<(i32, i32)>,
    print_skip: bool,
    bench: Option<String>,
    repeat: usize,
    diff_dir: Option<String>,
    coverage: Option<String>,
}

fn parse_args() -> Result<Options, String> {
    let mut o = Options {
        profile: std::env::var("GAIUS_FEATURES_PROFILE").unwrap_or_else(|_| "26.3".to_string()),
        gfir: String::new(),
        mode: Mode::Strict,
        check_heightmaps: false,
        check_diff: false,
        trace: None,
        full: Vec::new(),
        print_skip: false,
        bench: None,
        repeat: 5,
        diff_dir: None,
        coverage: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--profile" => o.profile = value("--profile")?,
            "--gfir" => o.gfir = value("--gfir")?,
            "--mode" => {
                o.mode = match value("--mode")?.as_str() {
                    "strict" => Mode::Strict,
                    "partial" => Mode::Partial,
                    other => return Err(format!("unknown mode {other}")),
                }
            }
            "--check-heightmaps" => o.check_heightmaps = true,
            "--check-diff" => o.check_diff = true,
            "--trace" => o.trace = Some(value("--trace")?),
            "--full" => {
                for part in value("--full")?.split(';').filter(|p| !p.is_empty()) {
                    let (x, z) = part.split_once(',').ok_or("bad --full entry")?;
                    o.full.push((
                        x.trim().parse().map_err(|_| "bad --full x")?,
                        z.trim().parse().map_err(|_| "bad --full z")?,
                    ));
                }
            }
            "--print-skip" => o.print_skip = true,
            "--bench" => o.bench = Some(value("--bench")?),
            "--diff-dir" => o.diff_dir = Some(value("--diff-dir")?),
            "--coverage" => o.coverage = Some(value("--coverage")?),
            "--repeat" => o.repeat = value("--repeat")?.parse().map_err(|_| "bad --repeat")?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if o.gfir.is_empty() {
        return Err("--gfir <image> is required".into());
    }
    if (o.check_heightmaps || o.check_diff) && (o.mode != Mode::Strict || o.bench.is_some() || o.coverage.is_some() || o.print_skip) {
        return Err("--check-heightmaps/--check-diff requires streaming strict mode".into());
    }
    Ok(o)
}

fn percentile(sorted: &[u64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[i.min(sorted.len() - 1)] as f64 / 1e6
}

/// Which fraction of the chunks of `dir` a strict-mode job could run, and what the rest is missing (feature types).
fn coverage(kernel: &mut Kernel<'_>, dir: &str) -> Result<(), String> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("read {dir}: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    paths.sort();
    let mut sets: Vec<std::collections::BTreeSet<String>> = Vec::new();
    let mut per_type: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for p in &paths {
        let frame = std::fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))?;
        let missing = kernel
            .missing_types(&frame)
            .map_err(|e| format!("{}: {e}", p.display()))?;
        for ty in missing.keys() {
            *per_type.entry(ty.clone()).or_default() += 1;
        }
        sets.push(missing.into_keys().collect());
    }
    let n = sets.len().max(1);
    let supported = sets.iter().filter(|s| s.is_empty()).count();
    println!(
        "COVERAGE chunks={} fullySupported={} ({:.1}%)",
        sets.len(),
        supported,
        100.0 * supported as f64 / n as f64
    );
    let mut order: Vec<(String, usize)> = per_type.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (ty, count) in &order {
        println!(
            "  needs {ty}: {count} chunks ({:.1}%)",
            100.0 * *count as f64 / n as f64
        );
    }
    // cumulative: the fraction of chunks that would run once the types are added in the order of their frequency
    let mut have: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for (ty, _) in &order {
        have.insert(ty);
        let ok = sets
            .iter()
            .filter(|s| s.iter().all(|t| have.contains(t.as_str())))
            .count();
        println!(
            "  + {ty}: {ok} chunks fully supported ({:.1}%)",
            100.0 * ok as f64 / n as f64
        );
    }
    Ok(())
}

/// Times every frame of `dir` (`repeat` rounds, the first round is the warm-up and not reported).
fn bench(kernel: &mut Kernel<'_>, dir: &str, mode: Mode, repeat: usize, diff_dir: Option<&str>) -> Result<(), String> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("read {dir}: {e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fsn1"))
        .collect();
    paths.sort();
    let frames: Vec<Vec<u8>> = paths
        .iter()
        .map(|p| std::fs::read(p).map_err(|e| format!("read {}: {e}", p.display())))
        .collect::<Result<_, _>>()?;
    let (mut decode, mut run, mut encode, mut total) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut declined = 0usize;
    let mut diff_bytes = 0usize;
    for round in 0..repeat.max(2) {
        for (idx, frame) in frames.iter().enumerate() {
            let t = std::time::Instant::now();
            match kernel.run(frame, mode, false) {
                Ok(out) => {
                    let all = u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX);
                    if round == 0 {
                        if let Some(d) = diff_dir {
                            let stem = paths[idx].file_stem().and_then(|s| s.to_str()).unwrap_or("frame");
                            std::fs::write(format!("{d}/{stem}.fdf1"), &out.diff)
                                .map_err(|e| format!("write diff: {e}"))?;
                        }
                    }
                    if round > 0 {
                        decode.push(out.phase_ns.decode);
                        run.push(out.phase_ns.run);
                        encode.push(out.phase_ns.encode);
                        total.push(all);
                        diff_bytes += out.diff.len();
                    }
                }
                Err(_) => declined += 1,
            }
        }
    }
    for v in [&mut decode, &mut run, &mut encode, &mut total] {
        v.sort_unstable();
    }
    let n = total.len().max(1);
    println!(
        "BENCH frames={} rounds={} jobs={} declined={declined} meanDiffBytes={} decodeMs p50={:.3} p95={:.3} mean={:.3} runMs p50={:.3} p95={:.3} mean={:.3} encodeMs p50={:.3} p95={:.3} mean={:.3} totalMs p50={:.3} p95={:.3} mean={:.3}",
        frames.len(),
        repeat.max(2) - 1,
        total.len(),
        diff_bytes / n,
        percentile(&decode, 0.5),
        percentile(&decode, 0.95),
        mean(&decode),
        percentile(&run, 0.5),
        percentile(&run, 0.95),
        mean(&run),
        percentile(&encode, 0.5),
        percentile(&encode, 0.95),
        mean(&encode),
        percentile(&total, 0.5),
        percentile(&total, 0.95),
        mean(&total)
    );
    Ok(())
}

fn mean(v: &[u64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<u64>() as f64 / v.len() as f64 / 1e6
    }
}

fn run() -> Result<(), String> {
    let o = parse_args()?;
    let bytes = std::fs::read(&o.gfir).map_err(|e| format!("read {}: {e}", o.gfir))?;
    #[cfg(feature = "features-kernel")]
    gaius_worldgen::features::ir::validate_gfir_profile(&bytes, &o.profile, &o.gfir)?;
    #[cfg(not(feature = "features-kernel"))]
    {
        if o.profile != "26.3" {
            return Err(format!("unsupported GFIR profile {} loaded by {}", o.profile, o.gfir));
        }
        if bytes.len() > gaius_worldgen::features::ir::MAX_IMAGE_BYTES {
            return Err(format!(
                "GFIR image loaded by {} is {} bytes, maximum is {}",
                o.gfir,
                bytes.len(),
                gaius_worldgen::features::ir::MAX_IMAGE_BYTES
            ));
        }
        gaius_worldgen::features::ir::assert_canonical_26_3_gfir(&bytes, &o.gfir);
    }
    let image = FeatureIr::decode_complete(&bytes).map_err(|e| format!("decode image: {e}"))?;
    let env = ExecEnv::new(image).map_err(|e| format!("environment: {e}"))?;
    if o.print_skip {
        let mut out = BufWriter::new(std::io::stdout().lock());
        for name in Kernel::unimplemented_names(&env) {
            writeln!(out, "{name}").map_err(|e| e.to_string())?;
        }
        return out.flush().map_err(|e| e.to_string());
    }
    let mut kernel = Kernel::new(&env);
    if let Some(dir) = &o.coverage {
        return coverage(&mut kernel, dir);
    }
    if let Some(dir) = &o.bench {
        return bench(&mut kernel, dir, o.mode, o.repeat, o.diff_dir.as_deref());
    }
    let mut trace_file = match &o.trace {
        Some(p) => Some(std::fs::File::create(p).map_err(|e| format!("create {p}: {e}"))?),
        None => None,
    };
    let mut stdin = BufReader::with_capacity(1 << 20, std::io::stdin().lock());
    let mut stdout = BufWriter::with_capacity(1 << 20, std::io::stdout().lock());
    let (mut jobs, mut declined, mut ran, mut skipped) = (0u64, 0u64, 0u64, 0u64);
    let mut decode_ns = Vec::new();
    let mut run_ns = Vec::new();
    let mut encode_ns = Vec::new();
    let mut frame = Vec::new();
    loop {
        let mut head = [0u8; 4];
        match stdin.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("read: {e}")),
        }
        let len = u32::from_le_bytes(head) as usize;
        if len > 64 << 20 {
            return Err(format!("frame of {len} bytes"));
        }
        frame.resize(len, 0);
        stdin.read_exact(&mut frame).map_err(|e| format!("read frame: {e}"))?;
        jobs += 1;
        let full = frame.len() >= 13 && {
            let x = i32::from_le_bytes([frame[5], frame[6], frame[7], frame[8]]);
            let z = i32::from_le_bytes([frame[9], frame[10], frame[11], frame[12]]);
            o.full.contains(&(x, z))
        };
        match kernel.run(&frame, o.mode, full) {
            Ok(outcome) => {
                ran += outcome.ran as u64;
                skipped += outcome.skipped as u64;
                decode_ns.push(outcome.phase_ns.decode);
                run_ns.push(outcome.phase_ns.run);
                encode_ns.push(outcome.phase_ns.encode);
                if let Some(f) = trace_file.as_mut() {
                    let mut text = String::new();
                    outcome.trace.write_text(&mut text, full);
                    f.write_all(text.as_bytes()).map_err(|e| format!("trace: {e}"))?;
                    f.flush().map_err(|e| format!("trace: {e}"))?;
                }
                let diff = if o.check_diff {
                    kernel.wrap_checked_diff(outcome.diff)
                } else if o.check_heightmaps {
                    kernel.wrap_checked_heightmaps(outcome.diff)
                } else {
                    outcome.diff
                };
                stdout
                    .write_all(&(diff.len() as u32).to_le_bytes())
                    .and_then(|()| stdout.write_all(&diff))
                    .and_then(|()| stdout.flush())
                    .map_err(|e| format!("write: {e}"))?;
            }
            Err(e) => {
                declined += 1;
                eprintln!("FEATURES_EXEC decline: {e}");
                stdout
                    .write_all(&0u32.to_le_bytes())
                    .and_then(|()| stdout.flush())
                    .map_err(|e| format!("write: {e}"))?;
            }
        }
    }
    for v in [&mut decode_ns, &mut run_ns, &mut encode_ns] {
        v.sort_unstable();
    }
    eprintln!(
        "FEATURES_EXEC jobs={jobs} declined={declined} featuresRan={ran} featuresSkipped={skipped} \
         decodeMs p50={:.3} p95={:.3} runMs p50={:.3} p95={:.3} encodeMs p50={:.3} p95={:.3}",
        percentile(&decode_ns, 0.5),
        percentile(&decode_ns, 0.95),
        percentile(&run_ns, 0.5),
        percentile(&run_ns, 0.95),
        percentile(&encode_ns, 0.5),
        percentile(&encode_ns, 0.95)
    );
    Ok(())
}

fn main() {
    if let Err(message) = run() {
        eprintln!("gaius-features-exec: {message}");
        std::process::exit(2);
    }
}
