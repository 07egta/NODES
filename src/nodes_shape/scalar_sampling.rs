//! CPU-only sampling for the existing two-plane scalar-field lattice.
//! Keep callback order, half-cell coordinates, clipping and zero ties identical.
//! No field or cancellation callback is required to be Send or Sync.

const MAX_RESOLUTION: usize = 64;
const MAX_SIDE: usize = MAX_RESOLUTION + 2;

pub(crate) struct ScalarGrid {
    side: usize,
    step: f64,
    // One common axis for the centered cube: (coordinate, box clipping term).
    // Fixed bounded scratch; no dense volume or per-plane allocation.
    axis: [(f64, f64); MAX_SIDE],
}

impl ScalarGrid {
    pub(crate) fn new(extent: f64, res: usize) -> Result<Self, String> {
        // Validate before adding, multiplying, dividing or allocating.
        if !extent.is_finite()
            || !(0.1..=1000.).contains(&extent)
            || !(8..=MAX_RESOLUTION).contains(&res)
        {
            return Err("陰関数の範囲または分解能が無効です。".into());
        }
        let side = res + 2;
        let step = 2. * extent / res as f64;
        let mut axis = [(0., 0.); MAX_SIDE];
        for (i, sample) in axis[..side].iter_mut().enumerate() {
            // The same arithmetic (not incremental addition) as Lattice::point_at.
            let p = -extent + (i as f64 - 0.5) * step;
            *sample = (p, p.abs() - extent);
        }
        Ok(Self { side, step, axis })
    }

    pub(crate) fn side(&self) -> usize {
        self.side
    }

    pub(crate) fn step(&self) -> f64 {
        self.step
    }

    /// Write just the selected ring-buffer plane in x-fastest order.
    /// The caller owns the two planes; do not allocate a temporary field array.
    pub(crate) fn fill_plane(
        &self,
        values: &mut [f64],
        z: usize,
        field: &impl Fn([f64; 3]) -> Result<f64, String>,
        check_cancel: &impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        let side = self.side;
        let plane = side * side;
        debug_assert_eq!(values.len(), 2 * plane);
        debug_assert!(z < side);
        let start = (z % 2) * plane;
        let axis = &self.axis[..side];
        let (pz, clip_z) = axis[z];
        for ((py, clip_y), row) in axis
            .iter()
            .copied()
            .zip(values[start..start + plane].chunks_exact_mut(side))
        {
            // Keep the original check before every row, not just per plane.
            check_cancel()?;
            let clip_yz = clip_y.max(clip_z);
            for ((px, clip_x), slot) in axis.iter().copied().zip(row) {
                let f = field([px, py, pz])?;
                if !f.is_finite() || f.abs() > 1e100 {
                    return Err("陰関数が有限の評価範囲を超えました。".into());
                }
                // All clipping terms are finite, and equal-magnitude subtraction
                // gives +0, so regrouping the maxima does not alter their bits.
                let v = f.max(clip_x.max(clip_yz));
                *slot = if v.abs() < 1e-9 { 1e-9 } else { v };
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    // Frozen sampling loop from the pinned main, independent of the axis cache.
    fn baseline_plane(
        extent: f64,
        side: usize,
        step: f64,
        z: usize,
        values: &mut [f64],
        field: &impl Fn([f64; 3]) -> Result<f64, String>,
        check_cancel: &impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        for y in 0..side {
            check_cancel()?;
            for x in 0..side {
                let p = [x, y, z].map(|i| -extent + (i as f64 - 0.5) * step);
                let clip = p
                    .into_iter()
                    .map(|v| v.abs() - extent)
                    .fold(f64::NEG_INFINITY, f64::max);
                let f = field(p)?;
                if !f.is_finite() || f.abs() > 1e100 {
                    return Err("陰関数が有限の評価範囲を超えました。".into());
                }
                let v = f.max(clip);
                let slot = ((z * side + y) * side + x) % values.len();
                values[slot] = if v.abs() < 1e-9 { 1e-9 } else { v };
            }
        }
        Ok(())
    }

    fn same_bits(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len());
        for (i, (a, b)) in a.iter().zip(b).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "ring slot {i}");
        }
    }

    #[test]
    fn ring_samples_match_baseline_bit_for_bit() {
        for (extent, res) in [(0.1, 8), (3.17, 9), (32., 24), (1000., 64)] {
            let grid = ScalarGrid::new(extent, res).unwrap();
            let side = grid.side();
            let step = 2. * extent / res as f64;
            assert_eq!(grid.step().to_bits(), step.to_bits());
            let mut old = vec![-123.; 2 * side * side];
            let mut new = old.clone();
            for z in 0..side {
                let field = |[x, y, z]: [f64; 3]| Ok(x * 0.7 + y * 0.13 - z * 0.29);
                baseline_plane(extent, side, step, z, &mut old, &field, &|| Ok(())).unwrap();
                grid.fill_plane(&mut new, z, &field, &|| Ok(())).unwrap();
                same_bits(&old, &new);
            }
            // Exact zero, negative zero, near-zero and constant negative fields.
            for value in [0., -0., -1e-12, 1e-12, -1., 1e100, -1e100] {
                let field = |_| Ok(value);
                for z in [0, 1, side - 2, side - 1] {
                    baseline_plane(extent, side, step, z, &mut old, &field, &|| Ok(())).unwrap();
                    grid.fill_plane(&mut new, z, &field, &|| Ok(())).unwrap();
                    same_bits(&old, &new);
                }
            }
        }
    }

    #[test]
    fn callback_coordinates_order_and_plane_isolation() {
        let extent = 3.17;
        let res = 9;
        let grid = ScalarGrid::new(extent, res).unwrap();
        let side = grid.side();
        let step = 2. * extent / res as f64;
        let plane = side * side;
        let mut values = vec![-123.; 2 * plane];
        let points = RefCell::new(Vec::new());
        let field = |p: [f64; 3]| {
            points.borrow_mut().push(p.map(f64::to_bits));
            Ok(-100.)
        };
        grid.fill_plane(&mut values, 3, &field, &|| Ok(())).unwrap();
        let points = points.into_inner();
        assert_eq!(points.len(), plane);
        for (i, point) in points.iter().enumerate() {
            let expected =
                [i % side, i / side, 3].map(|j| (-extent + (j as f64 - 0.5) * step).to_bits());
            assert_eq!(*point, expected);
        }
        assert!(values[..plane].iter().all(|&v| v == -123.));
        assert!(values[plane..].iter().all(|&v| v != -123.));
        assert!(values[plane] > 0.); // exterior clip
        assert!(values[plane + side + 1] < 0.); // interior
    }

    #[test]
    fn rejects_invalid_dimensions_before_sampling() {
        for res in [0, 1, 7, 65, usize::MAX] {
            assert!(ScalarGrid::new(1., res).is_err());
        }
        for extent in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -1.,
            0.,
            0.09,
            1000.01,
        ] {
            assert!(ScalarGrid::new(extent, 8).is_err());
        }
        assert!(ScalarGrid::new(0.1, 8).is_ok());
        assert!(ScalarGrid::new(1000., 64).is_ok());
    }

    #[test]
    fn cancellation_and_first_field_error_preserve_order() {
        let grid = ScalarGrid::new(2., 8).unwrap();
        let side = grid.side();
        let mut values = vec![-123.; 2 * side * side];
        let rows = Cell::new(0);
        let calls = Cell::new(0);
        let field = |_| {
            calls.set(calls.get() + 1);
            Ok(-1.)
        };
        let cancel = || {
            rows.set(rows.get() + 1);
            if rows.get() == 3 {
                Err("cancel".into())
            } else {
                Ok(())
            }
        };
        assert_eq!(
            grid.fill_plane(&mut values, 0, &field, &cancel)
                .unwrap_err(),
            "cancel"
        );
        assert_eq!(calls.get(), 2 * side);
        assert!(values[2 * side..].iter().all(|&v| v == -123.));

        calls.set(0);
        let field = |_| {
            calls.set(calls.get() + 1);
            if calls.get() == 4 {
                Err("first field error".into())
            } else {
                Ok(-1.)
            }
        };
        assert_eq!(
            grid.fill_plane(&mut values, 1, &field, &|| Ok(()))
                .unwrap_err(),
            "first field error"
        );
        assert_eq!(calls.get(), 4);
        for value in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1.01e100,
            -1.01e100,
        ] {
            let err = grid
                .fill_plane(&mut values, 0, &|_| Ok(value), &|| Ok(()))
                .unwrap_err();
            assert_eq!(err, "陰関数が有限の評価範囲を超えました。");
        }
    }

    fn median(mut times: Vec<Duration>) -> Duration {
        times.sort_unstable();
        times[times.len() / 2]
    }

    fn benchmark_field(name: &str, field: impl Fn([f64; 3]) -> Result<f64, String>) {
        for res in [8usize, 16, 24, 32, 48, 64] {
            let side = res + 2;
            let points = side.pow(3);
            let rounds = (500_000 / points).max(3);
            let extent = black_box(32.);
            let run = |candidate: bool| {
                let start = Instant::now();
                for _ in 0..rounds {
                    let mut values = vec![0.; 2 * side * side];
                    let grid = candidate.then(|| ScalarGrid::new(extent, res).unwrap());
                    for z in 0..side {
                        if let Some(grid) = &grid {
                            grid.fill_plane(&mut values, z, &field, &|| Ok(())).unwrap();
                        } else {
                            baseline_plane(
                                extent,
                                side,
                                2. * extent / res as f64,
                                z,
                                &mut values,
                                &field,
                                &|| Ok(()),
                            )
                            .unwrap();
                        }
                        black_box(&values);
                    }
                }
                start.elapsed()
            };
            // Warm up both paths, then alternate order to reduce timing bias.
            black_box(run(false));
            black_box(run(true));
            let (mut old, mut new) = (Vec::new(), Vec::new());
            for i in 0..7 {
                if i % 2 == 0 {
                    old.push(run(false));
                    new.push(run(true));
                } else {
                    new.push(run(true));
                    old.push(run(false));
                }
            }
            let old = median(old).as_secs_f64() * 1e3 / rounds as f64;
            let new = median(new).as_secs_f64() * 1e3 / rounds as f64;
            let heap = 2 * side * side * size_of::<f64>();
            let scratch = size_of::<ScalarGrid>();
            println!(
                "{name},{res},{points},{old:.6},{new:.6},{:.3},{heap},{heap},{scratch}",
                old / new
            );
        }
    }

    #[test]
    #[ignore = "informational sampling-only benchmark; run in optimized build"]
    fn scalar_grid_sampling_benchmark() {
        println!(
            "field,resolution,points,baseline_ms,candidate_ms,speedup,baseline_heap_bytes,candidate_heap_bytes,candidate_scratch_bytes"
        );
        benchmark_field("affine", |[x, y, z]| Ok(x * 0.7 + y * 0.13 - z * 0.29));
        benchmark_field("sphere", |[x, y, z]| Ok(x.hypot(y).hypot(z) - 14.));
        benchmark_field("gyroid", |[x, y, z]| {
            let [x, y, z] = [x, y, z].map(|v| v * std::f64::consts::TAU / 24.);
            Ok((x.sin() * y.cos() + y.sin() * z.cos() + z.sin() * x.cos()).abs() - 0.35)
        });
    }
}
