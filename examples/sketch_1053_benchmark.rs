//! Reproducible fixture timings: cargo run --release --locked --example sketch_1053_benchmark
//! Measures full solving separately from parsing. No arbitrary wall-clock test threshold.
use nodes::sketch_nodes::session::SketchSession;
use solidcraft_geom::Vec2;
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
    benchmark_drag()?;
    Ok(())
}

fn benchmark_drag() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = SketchSession::from_text("point p 3 4\ndistance origin p 5")?;
    if !session.solve().committed {
        return Err("drag fixture did not solve".into());
    }
    let p = session.sketch().resolve_point("p").ok_or("missing point")?;
    let targets = [Vec2::new(0.0, 5.0), Vec2::new(3.0, 4.0)];
    let frames = 100;
    let mut accepted = 0;
    let (mut total_ms, mut max_ms, mut max_error) = (0.0_f64, 0.0_f64, 0.0_f64);
    for i in 0..frames {
        let start = Instant::now();
        let moved = session.drag_point("p", targets[i % targets.len()], 0.5)?;
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        total_ms += elapsed_ms;
        max_ms = max_ms.max(elapsed_ms);
        if moved {
            accepted += 1;
        }
        let position = session.sketch().point(p).ok_or("missing point")?;
        let error = (position.dist(Vec2::ZERO) - 5.0).abs();
        if !error.is_finite() || error > solidcraft_sketch::CONSISTENT {
            return Err(format!("drag violated distance: {error}").into());
        }
        max_error = max_error.max(error);
    }
    if accepted == 0 {
        return Err("drag never accepted a frame".into());
    }
    println!("drag_frames,accepted,mean_ms,max_ms,max_distance_error");
    println!(
        "{frames},{accepted},{:.6},{max_ms:.6},{max_error:.3e}",
        total_ms / frames as f64
    );
    Ok(())
}
