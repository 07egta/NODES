//! CPU EDT timing and independent analytic accuracy. No GPU claim.
use nodes_gpu_compute::nearest::{Grid, voxel::distance_transform};
use std::{mem::size_of, sync::atomic::AtomicBool, time::Instant};

fn main() {
    let mut resolutions: Vec<usize> = std::env::args()
        .skip(1)
        .map(|arg| arg.parse().expect("integer resolution"))
        .collect();
    if resolutions.is_empty() {
        resolutions = vec![32, 64, 128];
    }
    let cancel = AtomicBool::new(false);
    println!("backend=cpu debug_assertions={}", cfg!(debug_assertions));
    for n in resolutions {
        assert!((2..=128).contains(&n), "resolution 2..=128");
        let grid = Grid {
            origin: [0.0; 3],
            spacing: [0.5, 0.75, 1.25],
            dimensions: [n; 3],
        };
        let count = grid.count().unwrap();
        let budget = count * 2 * size_of::<f64>()
            + n * (size_of::<usize>() + size_of::<f64>());
        let center = n / 2;
        for dense in [false, true] {
            let mut mask = vec![false; count];
            for (i, on) in mask.iter_mut().enumerate() {
                let [x, y, z] = [i % n, (i / n) % n, i / (n * n)];
                *on = if dense {
                    (x + y + z).is_multiple_of(2)
                } else {
                    [x, y, z] == [center; 3]
                };
            }
            // Independent analytic oracle, audited outside the timed region.
            let start = Instant::now();
            let field = distance_transform(grid, &mask, true, budget, &cancel).unwrap();
            let elapsed = start.elapsed();
            let mut max_error = 0.0_f64;
            let mut squared_error = 0.0_f64;
            for (i, &actual) in field.iter().enumerate() {
                let [x, y, z] = [i % n, (i / n) % n, i / (n * n)];
                let expected = if dense {
                    if mask[i] { 0.0 } else { 0.5 }
                } else {
                    let dx = x.abs_diff(center) as f64 * grid.spacing[0];
                    let dy = y.abs_diff(center) as f64 * grid.spacing[1];
                    let dz = z.abs_diff(center) as f64 * grid.spacing[2];
                    dx.hypot(dy).hypot(dz)
                };
                let error = (actual - expected).abs();
                max_error = max_error.max(error);
                squared_error += error * error;
            }
            let rms = (squared_error / count as f64).sqrt();
            println!(
                "resolution={n} samples={count} dense={dense} ms={:.3} logical_bytes={budget} max_error={max_error:e} rms_error={rms:e}",
                elapsed.as_secs_f64() * 1000.0
            );
            assert!(max_error <= 1e-10);
        }
    }
}
