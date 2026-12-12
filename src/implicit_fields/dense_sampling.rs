//! CPU dense scalar-grid sampling for implicit blends and graded TPMS only.
//! The independent two-plane sampler in nodes_shape is deliberately untouched.
use crate::engine::cancelled;
use crate::nodes_shape::Lattice;

const MAX_SIDE: usize = super::MAX_RES + 2;

/// Fill a bounded dense lattice in its original x-fastest order. The caller
/// validates the resolution before allocating the output buffer.
pub(super) fn fill(
    lattice: &mut Lattice,
    field: &impl Fn([f64; 3]) -> f64,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let dims = lattice.dims;
    if dims.iter().any(|&d| !(1..=MAX_SIDE).contains(&d)) {
        return Err("距離場の分解能が無効です。".into());
    }
    let mut axes = [[0.; MAX_SIDE]; 3];
    for (axis, coords) in axes.iter_mut().enumerate() {
        for (i, coord) in coords[..dims[axis]].iter_mut().enumerate() {
            // Exactly Lattice::point_at arithmetic, not cumulative addition.
            *coord = lattice.origin[axis] + (i as f64 - 0.5) * lattice.step[axis];
        }
    }
    let [xs, ys, zs] = &axes;
    for &z in &zs[..dims[2]] {
        cancelled(cancel)?;
        for &y in &ys[..dims[1]] {
            for &x in &xs[..dims[0]] {
                let g = field([x, y, z]);
                if !g.is_finite() {
                    return Err("距離場の値が無効です。".into());
                }
                lattice.values.push(if g.abs() < 1e-9 { 1e-9 } else { g });
            }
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

    fn grid(origin: [f64; 3], step: [f64; 3], dims: [usize; 3]) -> Lattice {
        Lattice {
            origin,
            step,
            dims,
            values: Vec::with_capacity(dims.iter().product()),
        }
    }

    // Frozen original polygonise sampling loop, independent of the axis cache.
    fn legacy_fill(
        lattice: &mut Lattice,
        field: &impl Fn([f64; 3]) -> f64,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let dims = lattice.dims;
        for z in 0..dims[2] {
            cancelled(cancel)?;
            for y in 0..dims[1] {
                for x in 0..dims[0] {
                    let g = field(lattice.point_at(x, y, z));
                    if !g.is_finite() {
                        return Err("距離場の値が無効です。".into());
                    }
                    lattice.values.push(if g.abs() < 1e-9 { 1e-9 } else { g });
                }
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
    fn dense_scalar_grid_matches_every_coordinate_and_value() {
        for dims in [[10, 6, 4], [18, 18, 18], [35, 11, 20], [66, 66, 66]] {
            let origin = [-7.3, 1e12, -0.];
            let step = [0.13, 0.0007, 3.25];
            let mut old = grid(origin, step, dims);
            let mut new = grid(origin, step, dims);
            let field = |p: [f64; 3]| p[0] * 0.13 - (p[1] - 1e12) * 0.7 + p[2] * 0.31;
            let calls = Cell::new(0usize);
            let checked = |p: [f64; 3]| {
                let id = calls.get();
                let x = id % dims[0];
                let y = (id / dims[0]) % dims[1];
                let z = id / (dims[0] * dims[1]);
                let expected = old.point_at(x, y, z);
                assert_eq!(p.map(f64::to_bits), expected.map(f64::to_bits));
                calls.set(id + 1);
                field(p)
            };
            fill(&mut new, &checked, &|| false).unwrap();
            legacy_fill(&mut old, &field, &|| false).unwrap();
            same_values(&old, &new);
            assert_eq!(calls.get(), dims.iter().product::<usize>());
        }
    }

    #[test]
    fn dense_scalar_grid_preserves_zero_ties_and_nonfinite_errors() {
        let mut old = grid([0.; 3], [1.; 3], [10, 6, 4]);
        let mut new = grid([0.; 3], [1.; 3], [10, 6, 4]);
        for value in [0., -0., 1e-12, -1e-12, -1., 1e101] {
            old.values.clear();
            new.values.clear();
            legacy_fill(&mut old, &|_| value, &|| false).unwrap();
            fill(&mut new, &|_| value, &|| false).unwrap();
            same_values(&old, &new);
        }

        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let run = |candidate| {
                let mut lattice = grid([0.; 3], [1.; 3], [10, 6, 4]);
                let calls = Cell::new(0usize);
                let field = |_| {
                    calls.set(calls.get() + 1);
                    if calls.get() == 13 { value } else { -1. }
                };
                let result = if candidate {
                    fill(&mut lattice, &field, &|| false)
                } else {
                    legacy_fill(&mut lattice, &field, &|| false)
                };
                (result, calls.get(), lattice.values)
            };
            let old = run(false);
            assert!(old.0.is_err());
            assert_eq!(old.1, 13);
            assert_eq!(run(true), old);
        }
    }

    #[test]
    fn dense_scalar_grid_keeps_cancellation_at_plane_boundaries() {
        let run = |candidate| {
            let mut lattice = grid([0.; 3], [1.; 3], [10, 6, 4]);
            let checks = Cell::new(0usize);
            let cancel = || {
                checks.set(checks.get() + 1);
                checks.get() == 3
            };
            let field = |p: [f64; 3]| p[0] + p[1] - p[2];
            let result = if candidate {
                fill(&mut lattice, &field, &cancel)
            } else {
                legacy_fill(&mut lattice, &field, &cancel)
            };
            (result, checks.get(), lattice.values)
        };
        let old = run(false);
        assert!(old.0.is_err());
        assert_eq!(old.1, 3);
        assert_eq!(old.2.len(), 120);
        assert_eq!(run(true), old);
    }

    // No timing threshold; direct stdout keeps the measurements in CI logs.
    fn benchmark_field(name: &str, field: impl Fn([f64; 3]) -> f64) {
        for res in [8, 16, 32, 64] {
            let side = res + 2;
            let extent = 17.3;
            let origin = [-extent; 3];
            let step = [2. * extent / res as f64; 3];
            let mut old = grid(origin, step, [side; 3]);
            let mut new = grid(origin, step, [side; 3]);
            let run = |candidate: bool, lattice: &mut Lattice| {
                lattice.values.clear();
                let start = Instant::now();
                if candidate {
                    fill(lattice, &field, &|| false).unwrap();
                } else {
                    legacy_fill(lattice, &field, &|| false).unwrap();
                }
                black_box(&lattice.values);
                start.elapsed().as_secs_f64() * 1000.
            };
            let mut old_times = [0.; 5];
            let mut new_times = [0.; 5];
            run(false, &mut old);
            run(true, &mut new);
            for i in 0..5 {
                if i % 2 == 0 {
                    old_times[i] = run(false, &mut old);
                    new_times[i] = run(true, &mut new);
                } else {
                    new_times[i] = run(true, &mut new);
                    old_times[i] = run(false, &mut old);
                }
                same_values(&old, &new);
            }
            old_times.sort_by(f64::total_cmp);
            new_times.sort_by(f64::total_cmp);
            writeln!(
                std::io::stdout().lock(),
                "dense-scalar-grid {name} res={res} samples={} old_ms={:.6} new_ms={:.6} old_heap={} new_heap={} axis_cache_bytes={}",
                side * side * side,
                old_times[2],
                new_times[2],
                old.values.capacity() * size_of::<f64>(),
                new.values.capacity() * size_of::<f64>(),
                size_of::<[[f64; MAX_SIDE]; 3]>(),
            )
            .unwrap();
        }
    }

    #[test]
    fn dense_scalar_grid_sampling_benchmark() {
        benchmark_field("linear", |p| p[0] * 0.13 - p[1] * 0.7 + p[2] * 0.31);
        benchmark_field("sphere", |p| crate::implicit::sphere_sdf(p, 9.));
    }
}
