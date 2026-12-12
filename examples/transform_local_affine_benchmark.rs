//! Run with cargo run --release --locked --example transform_local_affine_benchmark.
use nodes::gh_gaps::run_item;
use nodes::model::{NodeKind, Value};
use std::hint::black_box;
use std::time::Instant;

fn main() -> Result<(), String> {
    let center = Value::Point([10., 20., 30.]);
    let factor = Value::Number(1.25);
    for count in [1_000, 10_000, 100_000] {
        let points: Vec<_> = (0..count)
            .map(|i| Value::Point([f64::from(i), 3., 4.]))
            .collect();
        let evaluate = || -> Result<(), String> {
            for point in &points {
                let value = run_item(
                    NodeKind::ScaleAtPoint,
                    &[black_box(point), &center, &factor],
                    &|| false,
                )?;
                black_box(value);
            }
            Ok(())
        };
        evaluate()?;
        let mut times = Vec::new();
        for _ in 0..7 {
            let start = Instant::now();
            evaluate()?;
            times.push(start.elapsed().as_secs_f64() * 1000.);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{count} points: median {:.3} ms; max {:.3} ms",
            times[3], times[6]
        );
    }
    Ok(())
}
