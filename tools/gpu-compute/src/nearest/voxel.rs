//! CPU dense-grid reference and sparse GPU-preview adapter.
//! Distances are between voxel sample centres, in model units, not distances
//! to continuous voxel faces or exact polyhedral Voronoi cells.

use super::{
    Failure, Grid, Limits, MAX_SEEDS, Nearest, NearestKernel, Point, TileReport, Validation,
    check_cancel, plan, sample_grid,
};
use std::{mem::size_of, sync::atomic::AtomicBool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// Only in-grid sample centres are considered.
    FiniteDomain,
    /// Every sample centre outside the finite grid is empty.
    ExteriorEmpty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Morphology {
    Dilate,
    Erode,
}

fn filled<T: Clone>(count: usize, value: T) -> Result<Vec<T>, Failure> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(count)
        .map_err(|_| Failure::ResourceLimit)?;
    output.resize(count, value);
    Ok(output)
}

fn index_position(grid: Grid, index: usize) -> [usize; 3] {
    let [nx, ny, _] = grid.dimensions;
    [index % nx, (index / nx) % ny, index / (nx * ny)]
}

/// Exact separable Euclidean distance transform of a finite rectangular
/// sample lattice, up to f64 arithmetic error. Anisotropic pitch is supported.
/// No target samples => positive infinity everywhere, explicitly representing
/// no finite nearest target (not a successful finite geometry).
///
/// Budget includes two dense f64 buffers, axis scratch, and returned field.
/// Caller mask, allocator metadata and driver memory are excluded.
/// Cost is O(N) for three axes, independent of the number of occupied samples.
pub fn distance_transform(
    grid: Grid,
    occupied: &[bool],
    target: bool,
    host_budget_bytes: usize,
    cancel: &AtomicBool,
) -> Result<Vec<f64>, Failure> {
    check_cancel(cancel)?;
    let count = grid.count()?;
    if occupied.len() != count {
        return Err(Failure::InvalidInput);
    }
    let max_axis = grid
        .dimensions
        .into_iter()
        .max()
        .ok_or(Failure::InvalidInput)?;
    let bytes = count
        .checked_mul(2 * size_of::<f64>())
        .and_then(|n| n.checked_add(max_axis * (size_of::<usize>() + size_of::<f64>())))
        .ok_or(Failure::ResourceLimit)?;
    if bytes > host_budget_bytes {
        return Err(Failure::ResourceLimit);
    }

    // Normalize by the largest pitch, avoiding squaring large model units.
    // Reject extreme anisotropy rather than silently underflowing a weight.
    let scale = grid.spacing.into_iter().fold(0.0_f64, f64::max);
    let ratios = grid.spacing.map(|s| s / scale);
    if ratios.iter().any(|&r| r < 1e-100) {
        return Err(Failure::InvalidInput);
    }
    let extents: Point = std::array::from_fn(|i| grid.spacing[i] * (grid.dimensions[i] - 1) as f64);
    if !extents[0].hypot(extents[1]).hypot(extents[2]).is_finite() {
        return Err(Failure::InvalidInput);
    }
    let weights = ratios.map(|r| r * r);
    let mut values = filled(count, f64::INFINITY)?;
    let mut next = filled(count, f64::INFINITY)?;
    let mut sites = filled(max_axis, 0_usize)?;
    let mut breaks = filled(max_axis, 0.0_f64)?;
    for (i, &on) in occupied.iter().enumerate() {
        if i % 4096 == 0 {
            check_cancel(cancel)?;
        }
        if on == target {
            values[i] = 0.0;
        }
    }

    let [nx, ny, nz] = grid.dimensions;
    for (length, stride, weight) in [
        (nx, 1, weights[0]),
        (ny, nx, weights[1]),
        (nz, nx * ny, weights[2]),
    ] {
        // Each line is visited once; use block/offset loops rather than
        // scanning all samples to discover starting indices.
        for block in (0..count).step_by(length * stride) {
            for offset in 0..stride {
                check_cancel(cancel)?;
                let base = block + offset;
                let mut used = 0;
                // Lower envelope of finite weighted parabolas.
                for q in 0..length {
                    let f = values[base + q * stride];
                    if !f.is_finite() {
                        continue;
                    }
                    let mut crossing = f64::NEG_INFINITY;
                    while used > 0 {
                        let v = sites[used - 1];
                        let delta = (q - v) as f64;
                        crossing = (f - values[base + v * stride]) / (2.0 * weight * delta)
                            + (q + v) as f64 * 0.5;
                        if crossing > breaks[used - 1] {
                            break;
                        }
                        used -= 1;
                    }
                    sites[used] = q;
                    breaks[used] = if used == 0 {
                        f64::NEG_INFINITY
                    } else {
                        crossing
                    };
                    used += 1;
                }
                let mut k = 0;
                for q in 0..length {
                    let dst = base + q * stride;
                    next[dst] = if used == 0 {
                        f64::INFINITY
                    } else {
                        while k + 1 < used && breaks[k + 1] < q as f64 {
                            k += 1;
                        }
                        let v = sites[k];
                        let d = q as f64 - v as f64;
                        values[base + v * stride] + weight * d * d
                    };
                }
            }
        }
        std::mem::swap(&mut values, &mut next);
    }

    for (i, value) in values.iter_mut().enumerate() {
        if i % 4096 == 0 {
            check_cancel(cancel)?;
        }
        if value.is_finite() {
            let distance = value.sqrt() * scale;
            if !distance.is_finite() || (*value > 0.0 && distance == 0.0) {
                return Err(Failure::InvalidOutput);
            }
            *value = distance;
        }
    }
    check_cancel(cancel)?;
    Ok(values)
}

/// Euclidean ball dilation/erosion of the sampled mask. At radius zero the
/// input is unchanged. ExteriorEmpty erosion measures the nearest outside
/// sample centre, one pitch beyond each boundary, not the voxel face.
/// No mesh, wrapping or continuous-solid guarantee.
pub fn morphology(
    grid: Grid,
    occupied: &[bool],
    operation: Morphology,
    radius: f64,
    boundary: Boundary,
    host_budget_bytes: usize,
    cancel: &AtomicBool,
) -> Result<Vec<bool>, Failure> {
    if !radius.is_finite() || radius < 0.0 {
        return Err(Failure::InvalidInput);
    }
    let target = operation == Morphology::Dilate;
    let distances = distance_transform(grid, occupied, target, host_budget_bytes, cancel)?;
    // Distance-transform peak (two f64 arrays + scratch) already exceeds
    // this final live f64 array plus one bool per sample.
    let mut result = filled(distances.len(), false)?;
    for (i, &distance) in distances.iter().enumerate() {
        if i % 4096 == 0 {
            check_cancel(cancel)?;
        }
        let mut d = distance;
        if !target && boundary == Boundary::ExteriorEmpty {
            let p = index_position(grid, i);
            for (axis, &coordinate) in p.iter().enumerate() {
                let steps = (coordinate + 1).min(grid.dimensions[axis] - coordinate);
                d = d.min(steps as f64 * grid.spacing[axis]);
            }
        }
        result[i] = if target {
            d <= radius
        } else {
            occupied[i] && d > radius
        };
    }
    check_cancel(cancel)?;
    Ok(result)
}

#[derive(Clone, Copy, Debug)]
pub struct MaskPreviewOptions {
    pub target: bool,
    pub limits: Limits,
    pub tolerance: f64,
    pub validation: Validation,
}

/// Sparse mask distance preview on the existing nearest-seed kernel.
/// Uses grid-relative coordinates to avoid cancellation at large world origins.
/// Label is the index in the X-fastest list of target voxels (not a CAD ID).
/// For dense masks, no-target masks, or insufficient work/memory budget,
/// use distance_transform; this route never silently drops seeds.
/// Full checks every sampled GPU result against the original f64 coordinates;
/// SampledPreview leaves unchecked errors unknown. Discard output on error.
pub fn sample_sparse_mask_distances(
    grid: Grid,
    occupied: &[bool],
    options: MaskPreviewOptions,
    gpu: Option<&mut NearestKernel<'_>>,
    cancel: &AtomicBool,
    mut sink: impl FnMut(usize, &[Nearest], &TileReport) -> Result<(), Failure>,
) -> Result<(), Failure> {
    check_cancel(cancel)?;
    let count = grid.count()?;
    if occupied.len() != count {
        return Err(Failure::InvalidInput);
    }
    let MaskPreviewOptions {
        target,
        mut limits,
        tolerance,
        validation,
    } = options;
    let mut targets = 0;
    for (i, &on) in occupied.iter().enumerate() {
        if i % 4096 == 0 {
            check_cancel(cancel)?;
        }
        if on == target {
            targets += 1;
            if targets > MAX_SEEDS {
                return Err(Failure::ResourceLimit);
            }
        }
    }
    if targets == 0 {
        return Err(Failure::InvalidInput);
    }
    let seed_bytes = targets * size_of::<Point>();
    limits.host_scratch_bytes = limits
        .host_scratch_bytes
        .checked_sub(seed_bytes)
        .ok_or(Failure::ResourceLimit)?;
    plan(count, targets, limits)?;
    let local = Grid {
        origin: [0.0; 3],
        ..grid
    };
    local.count()?;
    let mut seeds = Vec::new();
    seeds
        .try_reserve_exact(targets)
        .map_err(|_| Failure::ResourceLimit)?;
    for (i, &on) in occupied.iter().enumerate() {
        if i % 4096 == 0 {
            check_cancel(cancel)?;
        }
        if on == target {
            seeds.push(local.point(i));
        }
    }
    sample_grid(
        local,
        &seeds,
        limits,
        tolerance,
        validation,
        gpu,
        cancel,
        |offset, values, report| {
            let mut report = report.clone();
            report.logical_host_scratch_bound += seed_bytes;
            sink(offset, values, &report)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: usize = 1024 * 1024;

    fn grid() -> Grid {
        Grid {
            origin: [100.0, -200.0, 10.0],
            spacing: [0.5, 1.0, 2.0],
            dimensions: [5, 4, 3],
        }
    }

    #[test]
    fn anisotropic_dense_reference_matches_independent_brute_force() {
        let g = grid();
        let cancel = AtomicBool::new(false);
        let n = g.count().unwrap();
        for pattern in 0..9 {
            let mask: Vec<bool> = (0..n)
                .map(|i| (i * 17 + pattern * 13) % 11 < pattern)
                .collect();
            for target in [true, false] {
                let actual = distance_transform(g, &mask, target, BUDGET, &cancel).unwrap();
                for (i, &value) in actual.iter().enumerate() {
                    let p = g.point(i);
                    let expected = mask
                        .iter()
                        .enumerate()
                        .filter(|&(_, &on)| on == target)
                        .map(|(j, _)| {
                            let q = g.point(j);
                            (p[0] - q[0]).hypot(p[1] - q[1]).hypot(p[2] - q[2])
                        })
                        .fold(f64::INFINITY, f64::min);
                    assert!(value == expected || (value - expected).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn finite_and_exterior_boundary_morphology() {
        let g = Grid {
            origin: [0.; 3],
            spacing: [1.; 3],
            dimensions: [3; 3],
        };
        let cancel = AtomicBool::new(false);
        let mut seed = vec![false; 27];
        seed[13] = true;
        let expanded = morphology(
            g,
            &seed,
            Morphology::Dilate,
            1.0,
            Boundary::ExteriorEmpty,
            BUDGET,
            &cancel,
        )
        .unwrap();
        assert_eq!(expanded.iter().filter(|&&v| v).count(), 7);
        let full = vec![true; 27];
        let eroded = morphology(
            g,
            &full,
            Morphology::Erode,
            1.0,
            Boundary::ExteriorEmpty,
            BUDGET,
            &cancel,
        )
        .unwrap();
        assert_eq!(eroded, seed);
        assert_eq!(
            morphology(
                g,
                &full,
                Morphology::Erode,
                1.0,
                Boundary::FiniteDomain,
                BUDGET,
                &cancel
            )
            .unwrap(),
            full
        );
        assert_eq!(
            morphology(
                g,
                &seed,
                Morphology::Erode,
                0.0,
                Boundary::ExteriorEmpty,
                BUDGET,
                &cancel
            )
            .unwrap(),
            seed
        );
        assert_eq!(
            morphology(
                g,
                &[false; 27],
                Morphology::Dilate,
                20.0,
                Boundary::ExteriorEmpty,
                BUDGET,
                &cancel
            )
            .unwrap(),
            vec![false; 27]
        );
    }

    #[test]
    fn bounds_cancellation_and_sparse_stream_match_dense() {
        let g = grid();
        let cancel = AtomicBool::new(false);
        let mut mask = vec![false; g.count().unwrap()];
        mask[0] = true;
        mask[31] = true;
        assert_eq!(
            distance_transform(g, &mask, true, 1, &cancel),
            Err(Failure::ResourceLimit)
        );
        assert_eq!(
            distance_transform(g, &mask[..2], true, BUDGET, &cancel),
            Err(Failure::InvalidInput)
        );
        let expected = distance_transform(g, &mask, true, BUDGET, &cancel).unwrap();
        let mut actual = Vec::new();
        sample_sparse_mask_distances(
            g,
            &mask,
            MaskPreviewOptions {
                target: true,
                limits: Limits {
                    tile_samples: 7,
                    host_scratch_bytes: BUDGET,
                },
                tolerance: 1e-6,
                validation: Validation::Full,
            },
            None,
            &cancel,
            |offset, values, report| {
                assert_eq!(offset, actual.len());
                assert!(report.logical_host_scratch_bound <= BUDGET);
                actual.extend(values.iter().map(|v| v.distance));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 1e-12);
        }
        let stopped = AtomicBool::new(true);
        assert_eq!(
            distance_transform(g, &mask, true, BUDGET, &stopped),
            Err(Failure::Cancelled)
        );
    }

    #[test]
    #[ignore = "requires a physical DX12 or Vulkan adapter"]
    fn sparse_hardware_preview_matches_dense_reference() {
        let g = grid();
        let cancel = AtomicBool::new(false);
        let mut mask = vec![false; g.count().unwrap()];
        mask[0] = true;
        mask[31] = true;
        let expected = distance_transform(g, &mask, true, BUDGET, &cancel).unwrap();
        let mut engine = crate::GpuEngine::new(
            wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            32,
            32 * 64 + 64,
        )
        .unwrap();
        let mut kernel = NearestKernel::new(&mut engine).unwrap();
        let mut actual = Vec::new();
        sample_sparse_mask_distances(
            g,
            &mask,
            MaskPreviewOptions {
                target: true,
                limits: Limits {
                    tile_samples: 7,
                    host_scratch_bytes: BUDGET,
                },
                tolerance: 1e-5,
                validation: Validation::Full,
            },
            Some(&mut kernel),
            &cancel,
            |offset, values, report| {
                assert_eq!(offset, actual.len());
                assert_eq!(report.route, crate::nearest::Route::GpuVerified);
                actual.extend(values.iter().map(|v| v.distance));
                Ok(())
            },
        )
        .unwrap();
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() <= 1e-5);
        }
    }
}
