//! Run: cargo run --release --example nurbs_precision_omega05
//! Reports measured wall time and maximum point deviation, not a speed claim.
use nodes::surface_kernel::NurbsSurface;
use std::{hint::black_box, time::Instant};

fn main() {
    let original = NurbsSurface::vase(10., 12., 8., 30.).unwrap();
    let start = Instant::now();
    for _ in 0..1000 {
        black_box(original.insert_knot(true, 0.125, &|| false).unwrap());
    }
    println!("1000 knot insertions: {:?}", start.elapsed());
    let refined = original.insert_knot(true, 0.125, &|| false).unwrap();
    let mut max_error = 0.0_f64;
    let start = Instant::now();
    for i in 0..=100 {
        for j in 0..=100 {
            let u = i as f64 / 100.;
            let v = j as f64 / 100.;
            let a = original.evaluate(u, v).unwrap().point;
            let b = refined.evaluate(u, v).unwrap().point;
            let error = (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2]);
            max_error = max_error.max(black_box(error));
        }
    }
    println!("20402 evaluations: {:?}", start.elapsed());
    println!("maximum sampled deviation: {max_error:.17e} mm");
}
