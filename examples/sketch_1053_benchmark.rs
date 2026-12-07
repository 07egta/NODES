//! Reproducible fixture timings: cargo run --release --locked --example sketch_1053_benchmark
//! Measures full solving separately from parsing. No arbitrary wall-clock test threshold.
use nodes::sketch_nodes::session::SketchSession;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("fixture,repeats,parse_mean_ms,solve_mean_ms,max_residual,max_iterations");
    let fixtures = [
        (
            "rectangle",
            include_str!("../tests/fixtures/sketch_1053/rectangle.txt"),
        ),
        (
            "plate",
            include_str!("../tests/fixtures/sketch_1053/plate.txt"),
        ),
        (
            "capsule",
            include_str!("../tests/fixtures/sketch_1053/capsule.txt"),
        ),
    ];
    let repeats = 50;
    for (name, source) in fixtures {
        let (mut parse_ms, mut solve_ms, mut max_residual) = (0.0_f64, 0.0_f64, 0.0_f64);
        let mut max_iterations = 0;
        for _ in 0..repeats {
            let start = Instant::now();
            let mut session = SketchSession::from_text(source)?;
            parse_ms += start.elapsed().as_secs_f64() * 1000.0;
            let start = Instant::now();
            let result = session.solve();
            solve_ms += start.elapsed().as_secs_f64() * 1000.0;
            if !result.committed || result.report.max_residual > 1e-6 {
                return Err(format!("{name}: {:?}", result.report).into());
            }
            max_residual = max_residual.max(result.report.max_residual);
            max_iterations = max_iterations.max(result.report.iterations);
        }
        println!(
            "{name},{repeats},{:.6},{:.6},{max_residual:.3e},{max_iterations}",
            parse_ms / f64::from(repeats),
            solve_ms / f64::from(repeats)
        );
    }
    Ok(())
}
