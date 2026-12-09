//! Run with cargo run --locked --release --example data_tree_conformance_benchmark.
//! Reports timings for current native adapters, not Grasshopper speed ratios.
use nodes::data_tree::{self as dt, MatchMode};
use nodes::model::{Tree, Value};
use std::hint::black_box;
use std::time::Instant;

const WARMUP: usize = 3;
const SAMPLES: usize = 21;

fn measure<T>(label: &str, mut work: impl FnMut() -> Result<T, String>) -> Result<(), String> {
    for _ in 0..WARMUP {
        drop(black_box(work()?));
    }
    let mut times = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        drop(black_box(work()?));
        times.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    times.sort_by(f64::total_cmp);
    let p95_index = (SAMPLES * 95).div_ceil(100) - 1;
    println!(
        "{label},{},{:.6},{:.6}",
        SAMPLES,
        times[SAMPLES / 2],
        times[p95_index]
    );
    Ok(())
}

fn fixture(rows: u32, cols: u32) -> Tree {
    Tree {
        branches: (0..rows)
            .map(|r| {
                let values = (0..cols)
                    .map(|c| Value::Number(f64::from(r * cols + c)))
                    .collect();
                (vec![7, r], values)
            })
            .collect(),
    }
}

fn main() -> Result<(), String> {
    println!("operation,samples,p50_ms,p95_ms");
    for (rows, cols) in [(16, 16), (64, 64), (128, 64)] {
        let input = fixture(rows, cols);
        dt::validate_topology(&input)?;
        let suffix = format!("{rows}x{cols}");
        measure(&format!("flatten_{suffix}"), || {
            dt::flatten(black_box(&input))
        })?;
        measure(&format!("graft_{suffix}"), || dt::graft(black_box(&input)))?;
        measure(&format!("simplify_{suffix}"), || {
            dt::simplify(black_box(&input))
        })?;
        measure(&format!("flip_{suffix}"), || {
            dt::flip_matrix(black_box(&input))
        })?;
        measure(&format!("mapper_{suffix}"), || {
            dt::path_mapper(black_box(&input), "{A;B}->{B;A}")
        })?;
        let inputs = [input, fixture(rows / 2, cols / 2)];
        for mode in [MatchMode::Shortest, MatchMode::Longest] {
            measure(&format!("{mode:?}_{suffix}"), || {
                dt::match_reference(black_box(&inputs), mode, &|| false)
            })?;
        }
    }
    for (a, b) in [(16, 16), (64, 64), (128, 128)] {
        let inputs = [fixture(1, a), fixture(1, b)];
        measure(&format!("cross_{a}x{b}"), || {
            dt::cross_reference(black_box(&inputs))
        })?;
    }
    Ok(())
}
