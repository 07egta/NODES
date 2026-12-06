//! Opt-in benchmark for opening the stock `.morph` examples.
//!
//! Run with a release build on the same machine before and after a change:
//!
//! ```text
//! cargo test --release --test persistence_load_bench -- --ignored --nocapture
//! ```
//!
//! The timed loop decodes already-read bytes so the OS page cache / antivirus
//! scanning does not drown the CPU work. It measures the *reference* decoder
//! (the pre-optimization two-pass algorithm, kept in this file) and the
//! production `persistence::decode_project` back to back in one process and
//! alternating their order. On the unmodified tree both are the same algorithm,
//! so their paired ratio is an A/A noise floor. After an optimization the
//! production side is the candidate and the reference side stays the baseline.
//!
//! A separate, smaller sample times the public `persistence::load` end to end
//! (including file I/O) so the file-read share is visible and honestly reported
//! even when the machine's I/O is noisy.
//!
//! The non-ignored test at the bottom pins the optimized decoder to the
//! reference result for every stock example.

use nodes::persistence::{self, Project};
use serde::Deserialize;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Deserialize)]
struct Header {
    schema_version: u32,
}

const EXAMPLES: &[&str] = &[
    "01.morph",
    "04.morph",
    "06.morph",
    "10.morph",
    "14.morph",
    "surface-curvature-study.morph",
];

const DECODE_WARMUP: usize = 200;
const DECODE_ITERATIONS: usize = 2_000;
const LOAD_ITERATIONS: usize = 30;

fn example_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(name)
}

/// The pre-optimization decoder: parse the envelope, then the whole project in
/// a second pass. Kept as the fixed reference both for the equivalence test and
/// for the paired benchmark.
fn reference_decode(bytes: &[u8]) -> Result<Project, String> {
    let header: Header = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if header.schema_version != persistence::SCHEMA_VERSION {
        return Err(format!("v{}", header.schema_version));
    }
    let mut project: Project = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    nodes::compatibility::normalize_legacy_inputs(&mut project.graph)?;
    project.validate()?;
    Ok(project)
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    sorted[sorted.len() / 2]
}

/// Paired decode timings, alternating which decoder runs first each iteration so
/// slow drift affects both sides equally.
fn time_decode_pair(bytes: &[u8], iterations: usize) -> (Vec<f64>, Vec<f64>) {
    let mut reference = Vec::with_capacity(iterations);
    let mut production = Vec::with_capacity(iterations);
    for index in 0..iterations {
        if index % 2 == 0 {
            let started = Instant::now();
            black_box(reference_decode(bytes).expect("reference decode"));
            reference.push(started.elapsed().as_secs_f64() * 1e6);

            let started = Instant::now();
            black_box(persistence::decode_project(bytes).expect("production decode"));
            production.push(started.elapsed().as_secs_f64() * 1e6);
        } else {
            let started = Instant::now();
            black_box(persistence::decode_project(bytes).expect("production decode"));
            production.push(started.elapsed().as_secs_f64() * 1e6);

            let started = Instant::now();
            black_box(reference_decode(bytes).expect("reference decode"));
            reference.push(started.elapsed().as_secs_f64() * 1e6);
        }
    }
    (reference, production)
}

/// Per-phase cost of the reference algorithm, for diagnosis only.
fn reference_phase_means(bytes: &[u8], iterations: usize) -> (f64, f64, f64) {
    let mut parse = 0.0;
    let mut normalize = 0.0;
    let mut validate = 0.0;
    for _ in 0..iterations {
        let started = Instant::now();
        let header: Header = serde_json::from_slice(black_box(bytes)).expect("parse header");
        assert_eq!(header.schema_version, persistence::SCHEMA_VERSION);
        let mut project: Project = serde_json::from_slice(black_box(bytes)).expect("parse project");
        parse += started.elapsed().as_secs_f64() * 1e6;

        let started = Instant::now();
        nodes::compatibility::normalize_legacy_inputs(&mut project.graph).expect("normalize");
        normalize += started.elapsed().as_secs_f64() * 1e6;

        let started = Instant::now();
        project.validate().expect("validate");
        validate += started.elapsed().as_secs_f64() * 1e6;
    }
    let n = iterations as f64;
    (parse / n, normalize / n, validate / n)
}

fn time_load(path: &Path, iterations: usize) -> Vec<f64> {
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let started = Instant::now();
        black_box(persistence::load(path).expect("load"));
        samples.push(started.elapsed().as_secs_f64() * 1e6);
    }
    samples
}

#[test]
#[ignore = "manual release benchmark of stock example load/startup"]
fn benchmark_stock_example_load_phases() {
    println!("# decode-only, in-memory bytes (no file I/O inside the timed loop)");
    println!(
        "example,nodes,bytes,ref_mean_us,prod_mean_us,ref_p50_us,prod_p50_us,speedup_mean,speedup_min,speedup_max"
    );
    let mut decode_rows = Vec::new();
    for name in EXAMPLES {
        let path = example_path(name);
        let bytes_len = std::fs::metadata(&path).expect("metadata").len();
        let bytes = std::fs::read(&path).expect("read example");
        let project = reference_decode(&bytes).expect("reference decode");
        let nodes = project.graph.nodes.len();

        for _ in 0..DECODE_WARMUP {
            let _ = time_decode_pair(&bytes, 1);
        }
        let (reference, production) = time_decode_pair(&bytes, DECODE_ITERATIONS);
        let paired: Vec<f64> = reference
            .iter()
            .zip(&production)
            .map(|(reference, production)| reference / production)
            .collect();
        println!(
            "{name},{nodes},{bytes_len},{:.3},{:.3},{:.3},{:.3},{:.4},{:.4},{:.4}",
            mean(&reference),
            mean(&production),
            median(&reference),
            median(&production),
            mean(&paired),
            paired.iter().copied().fold(f64::INFINITY, f64::min),
            paired.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        );
        decode_rows.push((
            name.to_string(),
            nodes,
            bytes_len,
            bytes,
            reference,
            production,
        ));
    }

    println!();
    println!("# reference phase breakdown (pre-optimization two-pass algorithm)");
    println!("example,nodes,parse_us,normalize_us,validate_us");
    for (name, nodes, _, bytes, _, _) in &decode_rows {
        let (parse, normalize, validate) = reference_phase_means(bytes, 1_000);
        println!("{name},{nodes},{parse:.3},{normalize:.3},{validate:.3}");
    }

    println!();
    println!("# persistence::load end to end (includes OS file I/O; environment-dependent)");
    println!("example,nodes,load_mean_us,load_p50_us,load_min_us");
    for (name, nodes, _, _, _, _) in &decode_rows {
        let path = example_path(name);
        let _ = time_load(&path, 3);
        let samples = time_load(&path, LOAD_ITERATIONS);
        println!(
            "{name},{nodes},{:.3},{:.3},{:.3}",
            mean(&samples),
            median(&samples),
            samples.iter().copied().fold(f64::INFINITY, f64::min),
        );
    }
}

/// The optimized decoder must produce exactly the project the original
/// two-pass reference produces for every stock example. This also proves the
/// optimization does not alter the file format or compatibility behavior.
#[test]
fn stock_examples_match_reference_decode() {
    for name in EXAMPLES {
        let path = example_path(name);
        let bytes = std::fs::read(&path).expect("read example");
        let expected = reference_decode(&bytes).expect("reference decode");
        let loaded = persistence::decode_project(&bytes).expect("optimized decode");
        assert_eq!(loaded, expected, "{name}");
        assert!(
            !loaded.graph.nodes.is_empty(),
            "{name} should contain stock nodes"
        );
    }
}

/// A future schema may change the graph shape so `Project` no longer decodes.
/// The explicit version error must still win over the structural parse error,
/// which is the reason the old code read the envelope first.
#[test]
fn future_schema_shape_still_reports_version() {
    let bytes = br#"{"schema_version":42,"name":"future","graph":"different shape"}"#;
    let error = persistence::decode_project(bytes).unwrap_err();
    assert!(error.contains("v42"), "{error}");
}
