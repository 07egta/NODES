//! CPU scalar-grid sampling only. Keep the original half-cell coordinate formula,
//! x-fastest ordering, rolling plane storage, and serial callback semantics.
use super::Lattice;
use crate::engine::cancelled;

const MAX_SIDE: usize = 66; // Existing 64 cells plus the two clipping samples.

pub(crate) struct ScalarGridAxes {
    coordinates: [[f64; MAX_SIDE]; 3],
    nx: usize,
}

impl ScalarGridAxes {
    pub(crate) fn new(grid: &Lattice) -> Result<Self, String> {
        if grid.dims.iter().any(|&d| !(1..=MAX_SIDE).contains(&d)) {
            return Err("陰関数の分解能が無効です。".into());
        }
        let mut coordinates = [[0.; MAX_SIDE]; 3];
        for (axis, values) in coordinates.iter_mut().enumerate() {
            for (i, value) in values[..grid.dims[axis]].iter_mut().enumerate() {
                // Do not use cumulative addition: this expression must match point_at.
                *value = grid.origin[axis] + (i as f64 - 0.5) * grid.step[axis];
            }
        }
        Ok(Self {
            coordinates,
            nx: grid.dims[0],
        })
    }

    pub(crate) fn row(&self, y: usize, z: usize) -> impl Iterator<Item = [f64; 3]> + '_ {
        let y = self.coordinates[1][y];
        let z = self.coordinates[2][z];
        self.coordinates[0][..self.nx]
            .iter()
            .map(move |&x| [x, y, z])
    }
}

/// Fill exactly one of the two rolling planes. The caller allocates two full
/// planes and validates the cubic resolution before invoking this helper.
pub(super) fn fill_clipped_plane(
    grid: &mut Lattice,
    axes: &ScalarGridAxes,
    z: usize,
    extent: f64,
    field: &impl Fn([f64; 3]) -> Result<f64, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let nx = grid.dims[0];
    let plane = nx * grid.dims[1];
    let start = (z % 2) * plane;
    for (y, row) in grid.values[start..start + plane]
        .chunks_exact_mut(nx)
        .enumerate()
    {
        cancelled(cancel)?;
        for (slot, p) in row.iter_mut().zip(axes.row(y, z)) {
            let clip = p
                .into_iter()
                .map(|v| v.abs() - extent)
                .fold(f64::NEG_INFINITY, f64::max);
            let f = field(p)?;
            if !f.is_finite() || f.abs() > 1e100 {
                return Err("陰関数が有限の評価範囲を超えました。".into());
            }
            let v = f.max(clip);
            // Preserve the old zero tie policy and the signed value.
            *slot = if v.abs() < 1e-9 { 1e-9 } else { v };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::hint::black_box;
    use std::io::Write;
    use std::time::Instant;

    fn grid(extent: f64, res: usize) -> Lattice {
        let side = res + 2;
        Lattice {
            origin: [-extent; 3],
            step: [2. * extent / res as f64; 3],
            dims: [side; 3],
            values: vec![0.; 2 * side * side],
        }
    }

    // Frozen main implementation: sample by global point/index, then modulo
    // into the two-plane buffer. Do not use the new coordinate cache here.
    fn legacy_fill(
        grid: &mut Lattice,
        z: usize,
        extent: f64,
        field: &impl Fn([f64; 3]) -> Result<f64, String>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let side = grid.dims[0];
        for y in 0..side {
            cancelled(cancel)?;
            for x in 0..side {
                let p = grid.point_at(x, y, z);
                let clip = p
                    .into_iter()
                    .map(|v| v.abs() - extent)
                    .fold(f64::NEG_INFINITY, f64::max);
                let f = field(p)?;
                if !f.is_finite() || f.abs() > 1e100 {
                    return Err("陰関数が有限の評価範囲を超えました。".into());
                }
                let v = f.max(clip);
                let slot = grid.index(x, y, z) % grid.values.len();
                grid.values[slot] = if v.abs() < 1e-9 { 1e-9 } else { v };
            }
        }
        Ok(())
    }

    fn same_values(a: &Lattice, b: &Lattice) {
        assert_eq!(a.values.len(), b.values.len());
        assert!(
            a.values
                .iter()
                .zip(&b.values)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn scalar_grid_rectangular_coordinates_match_every_legacy_point() {
        let grid = Lattice {
            origin: [-7.3, 1e12, -0.],
            step: [0.13, 0.0007, 3.25],
            dims: [66, 7, 3],
            values: Vec::new(),
        };
        let axes = ScalarGridAxes::new(&grid).unwrap();
        for z in 0..grid.dims[2] {
            for y in 0..grid.dims[1] {
                assert_eq!(axes.row(y, z).count(), grid.dims[0]);
                for (x, p) in axes.row(y, z).enumerate() {
                    assert_eq!(
                        p.map(f64::to_bits),
                        grid.point_at(x, y, z).map(f64::to_bits)
                    );
                }
            }
        }
    }

    #[test]
    fn scalar_grid_every_rolling_plane_matches_main() {
        for (extent, res) in [(0.1, 8), (7.3, 16), (43.1, 33), (1000., 64)] {
            let mut old = grid(extent, res);
            let mut new = grid(extent, res);
            let axes = ScalarGridAxes::new(&new).unwrap();
            let field = |p: [f64; 3]| Ok(p[0] * 0.13 - p[1] * 0.7 + p[2] * 0.31);
            for z in 0..res + 2 {
                legacy_fill(&mut old, z, extent, &field, &|| false).unwrap();
                fill_clipped_plane(&mut new, &axes, z, extent, &field, &|| false).unwrap();
                same_values(&old, &new);
            }
        }
    }

    #[test]
    fn scalar_grid_order_errors_cancellation_and_zero_ties() {
        let mut old = grid(4., 8);
        let mut new = grid(4., 8);
        let axes = ScalarGridAxes::new(&new).unwrap();
        let calls = Cell::new(0usize);
        fill_clipped_plane(
            &mut new,
            &axes,
            3,
            4.,
            &|p| {
                let id = calls.get();
                assert_eq!(p, old.point_at(id % 10, id / 10, 3));
                calls.set(id + 1);
                Ok(-0.)
            },
            &|| false,
        )
        .unwrap();
        assert_eq!(calls.get(), 100);
        legacy_fill(&mut old, 3, 4., &|_| Ok(-0.), &|| false).unwrap();
        same_values(&old, &new);
        assert_eq!(new.values[100 + 11].to_bits(), 1e-9f64.to_bits());

        for invalid in [f64::NAN, f64::INFINITY, -1e101] {
            let error = fill_clipped_plane(&mut new, &axes, 0, 4., &|_| Ok(invalid), &|| false)
                .unwrap_err();
            assert_eq!(
                error,
                legacy_fill(&mut old, 0, 4., &|_| Ok(invalid), &|| false).unwrap_err()
            );
        }
        assert_eq!(
            fill_clipped_plane(&mut new, &axes, 0, 4., &|_| Err("fixture".into()), &|| false)
                .unwrap_err(),
            "fixture"
        );
        let checks = Cell::new(0usize);
        let count = Cell::new(0usize);
        let error = fill_clipped_plane(
            &mut new,
            &axes,
            0,
            4.,
            &|_| {
                count.set(count.get() + 1);
                Ok(1.)
            },
            &|| {
                checks.set(checks.get() + 1);
                checks.get() == 3
            },
        )
        .unwrap_err();
        assert_eq!(error, "計算を停止しました。");
        assert_eq!(count.get(), 20);

        for res in [0, 7, 65, usize::MAX] {
            assert!(
                super::super::mesh_scalar_field(4., res, |_| panic!("sampled"), &|| false)
                    .is_err()
            );
        }
    }

    // Visible in CI logs even when libtest captures println. No timing assertion.
    fn benchmark_field(name: &str, field: impl Fn([f64; 3]) -> Result<f64, String>) {
        for res in [8, 16, 32, 64] {
            let extent = 17.3;
            let side = res + 2;
            let mut old_times = [0.; 5];
            let mut new_times = [0.; 5];
            let mut old = grid(extent, res);
            let mut new = grid(extent, res);
            let run_old = |grid: &mut Lattice| {
                let start = Instant::now();
                for z in 0..side {
                    legacy_fill(grid, z, extent, &field, &|| false).unwrap();
                }
                black_box(&grid.values);
                start.elapsed().as_secs_f64() * 1000.
            };
            let run_new = |grid: &mut Lattice| {
                let start = Instant::now();
                let axes = ScalarGridAxes::new(grid).unwrap();
                for z in 0..side {
                    fill_clipped_plane(grid, &axes, z, extent, &field, &|| false).unwrap();
                }
                black_box(&grid.values);
                start.elapsed().as_secs_f64() * 1000.
            };
            // Warm up each path; alternate ordering to reduce first-run bias.
            run_old(&mut old);
            run_new(&mut new);
            for i in 0..5 {
                if i % 2 == 0 {
                    old_times[i] = run_old(&mut old);
                    new_times[i] = run_new(&mut new);
                } else {
                    new_times[i] = run_new(&mut new);
                    old_times[i] = run_old(&mut old);
                }
                same_values(&old, &new);
            }
            old_times.sort_by(f64::total_cmp);
            new_times.sort_by(f64::total_cmp);
            writeln!(
                std::io::stdout().lock(),
                "scalar-grid {name} res={res} samples={} old_ms={:.6} new_ms={:.6} old_heap={} new_heap={} axis_cache_bytes={}",
                side * side * side,
                old_times[2],
                new_times[2],
                old.values.capacity() * size_of::<f64>(),
                new.values.capacity() * size_of::<f64>(),
                size_of::<ScalarGridAxes>(),
            )
            .unwrap();
        }
    }

    #[test]
    fn scalar_grid_sampling_benchmark() {
        benchmark_field("linear", |p| Ok(p[0] * 0.13 - p[1] * 0.7 + p[2] * 0.31));
        benchmark_field("sphere", |p| Ok(crate::implicit::sphere_sdf(p, 9.)));
    }
}
