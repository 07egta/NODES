//! Bounded point-to-plane residual batches. The public cloud remains AoS.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use super::{Point, tick};

const BLOCK: usize = 256;
// Provisional crossover: the paired native release benchmark must justify it.
const MIN_SIMD: usize = 65_536;

fn scalar(point: &Point, origin: Point, normal: Point) -> f64 {
    (0..3)
        .map(|j| (point[j] - origin[j]) * normal[j])
        .sum::<f64>()
        .abs()
}

fn scalar_block(points: &[Point], origin: Point, normal: Point, output: &mut [f64]) {
    for (point, out) in points.iter().zip(output) {
        *out = scalar(point, origin, normal);
    }
}

fn avx2_available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn select_simd(len: usize, permitted: bool, supported: bool) -> bool {
    permitted && supported && len >= MIN_SIMD
}

pub(super) fn plane_distances(
    points: &[Point],
    origin: Point,
    normal: Point,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<f64>, String> {
    distances_with(points, origin, normal, stop, true)
}

fn distances_with(
    points: &[Point],
    origin: Point,
    normal: Point,
    stop: &dyn Fn() -> bool,
    permit_simd: bool,
) -> Result<Vec<f64>, String> {
    let simd = select_simd(points.len(), permit_simd, avx2_available());
    distances_kernel(points, origin, normal, stop, simd)
}

fn distances_kernel(
    points: &[Point],
    origin: Point,
    normal: Point,
    stop: &dyn Fn() -> bool,
    simd: bool,
) -> Result<Vec<f64>, String> {
    if points.is_empty() {
        return Ok(Vec::new());
    }
    tick(0, stop)?;
    let mut output = vec![0.; points.len()];
    for (block, (input, out)) in points
        .chunks(BLOCK)
        .zip(output.chunks_mut(BLOCK))
        .enumerate()
    {
        if block != 0 {
            tick(block * BLOCK, stop)?;
        }
        if !try_simd(input, origin, normal, out, simd) {
            scalar_block(input, origin, normal, out);
        }
    }
    Ok(output)
}

#[cfg(target_arch = "x86_64")]
fn try_simd(
    points: &[Point],
    origin: Point,
    normal: Point,
    output: &mut [f64],
    enabled: bool,
) -> bool {
    if !enabled
        || !avx2_available()
        || !(4..=BLOCK).contains(&points.len())
        || output.len() != points.len()
    {
        return false;
    }
    // SAFETY: AVX2 support was checked above; it is the kernel's only
    // precondition. The length checks select the fast path, they are not
    // needed for memory safety (the kernel handles any lengths).
    unsafe { avx2_block(points, origin, normal, output) };
    true
}

#[cfg(not(target_arch = "x86_64"))]
fn try_simd(
    _points: &[Point],
    _origin: Point,
    _normal: Point,
    _output: &mut [f64],
    _enabled: bool,
) -> bool {
    false
}

/// Safe `#[target_feature]` kernel: its body contains no `unsafe`, so the
/// only obligation on callers is AVX2 support. Any slice lengths are sound:
/// at most `min(points, output)` results are written, the vector part covers
/// at most one `BLOCK` tile and the scalar loop finishes the rest. Lanes move
/// through `bytemuck::cast` (by-value, no alignment or pointer requirement).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn avx2_block(points: &[Point], origin: Point, normal: Point, output: &mut [f64]) {
    use bytemuck::cast;
    use std::arch::x86_64::*;

    let len = points.len().min(output.len());
    let full = len.min(BLOCK) / 4 * 4;
    let mut x = [0.; BLOCK];
    let mut y = [0.; BLOCK];
    let mut z = [0.; BLOCK];
    // One bounded AoSoA tile (6 KiB); no cloud-wide conversion or heap scratch.
    for (i, point) in points[..full].iter().enumerate() {
        x[i] = point[0];
        y[i] = point[1];
        z[i] = point[2];
    }
    let ox = _mm256_set1_pd(origin[0]);
    let oy = _mm256_set1_pd(origin[1]);
    let oz = _mm256_set1_pd(origin[2]);
    let nx = _mm256_set1_pd(normal[0]);
    let ny = _mm256_set1_pd(normal[1]);
    let nz = _mm256_set1_pd(normal[2]);
    let sign = _mm256_set1_pd(-0.0);
    let lanes = x[..full]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(y[..full].as_chunks::<4>().0)
        .zip(z[..full].as_chunks::<4>().0)
        .zip(output[..full].as_chunks_mut::<4>().0);
    for (((&px, &py), &pz), out) in lanes {
        let a = _mm256_mul_pd(_mm256_sub_pd(cast(px), ox), nx);
        let b = _mm256_mul_pd(_mm256_sub_pd(cast(py), oy), ny);
        let c = _mm256_mul_pd(_mm256_sub_pd(cast(pz), oz), nz);
        // Same left-to-right products and sums. No FMA or reduction across points.
        let d = _mm256_add_pd(_mm256_add_pd(a, b), c);
        *out = cast(_mm256_andnot_pd(sign, d));
    }
    scalar_block(&points[full..len], origin, normal, &mut output[full..len]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn assert_same(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected) {
            if b.is_nan() {
                assert!(a.is_nan());
            } else {
                assert_eq!(a.to_bits(), b.to_bits());
            }
        }
    }

    fn cloud(n: usize) -> Vec<Point> {
        (0..n)
            .map(|i| {
                [
                    (i % 997) as f64 * 0.13,
                    (i % 103) as f64 * -0.07,
                    (i % 59) as f64 * 0.11,
                ]
            })
            .collect()
    }

    #[test]
    fn dispatch_and_fallback_are_explicit() {
        assert!(!select_simd(MIN_SIMD, true, false));
        assert!(!select_simd(MIN_SIMD, false, true));
        assert!(!select_simd(MIN_SIMD - 1, true, true));
        assert!(select_simd(MIN_SIMD, true, true));
    }

    #[test]
    fn scalar_and_detected_simd_preserve_order_bits_and_tail() {
        let origin = [1.5, -2., 3.];
        let normal = [0.2, -0.8, 0.4];
        for n in [
            0,
            1,
            3,
            4,
            5,
            255,
            256,
            257,
            MIN_SIMD - 1,
            MIN_SIMD,
            MIN_SIMD + 3,
        ] {
            let points = cloud(n);
            let expected: Vec<_> = points.iter().map(|p| scalar(p, origin, normal)).collect();
            for permit in [false, true] {
                let actual = distances_with(&points, origin, normal, &|| false, permit).unwrap();
                assert_same(&actual, &expected);
            }
        }
    }

    #[test]
    fn exceptional_lanes_and_signed_zero() {
        let points = [
            [-0., 0., -0.],
            [f64::NAN, 1., 0.],
            [f64::INFINITY, -1., 0.],
            [f64::NEG_INFINITY, 1., 0.],
            [f64::from_bits(1), 0., 0.],
            [1e9, -1e9, 1e-9],
            [0., 0., 0.],
        ];
        let origin = [0.; 3];
        let normal = [1., -1., 1.];
        let expected: Vec<_> = points.iter().map(|p| scalar(p, origin, normal)).collect();
        let mut output = [0.; 7];
        scalar_block(&points, origin, normal, &mut output);
        assert_same(&output, &expected);
        if avx2_available() {
            assert!(try_simd(&points, origin, normal, &mut output, true));
            assert_same(&output, &expected);
        }
    }

    #[test]
    fn cancellation_keeps_original_block_boundaries() {
        let points = cloud(MIN_SIMD + 3);
        for permit in [false, true] {
            let calls = Cell::new(0);
            let stop = || {
                calls.set(calls.get() + 1);
                calls.get() == 3
            };
            assert_eq!(
                distances_with(&points, [0.; 3], [1.; 3], &stop, permit).unwrap_err(),
                "点群処理を中断しました。"
            );
            assert_eq!(calls.get(), 3);
        }
    }

    #[test]
    fn simd_wrapper_rejects_invalid_slice_shapes() {
        let points = cloud(BLOCK + 1);
        let mut output = vec![0.; BLOCK + 1];
        assert!(!try_simd(&points, [0.; 3], [1.; 3], &mut output, true));
        assert!(!try_simd(
            &points[..4],
            [0.; 3],
            [1.; 3],
            &mut output[..3],
            true
        ));
    }

    /// Unsafe-boundary edge cases (#1391): the AVX2 kernel is called directly
    /// with empty input, unaligned sub-slices, inputs longer than one tile and
    /// mismatched output lengths. Only `min(points, output)` slots are written.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn avx2_kernel_is_sound_for_any_slice_shape() {
        if !avx2_available() {
            return;
        }
        let origin = [1.5, -2., 3.];
        let normal = [0.2, -0.8, 0.4];
        let points = cloud(3 * BLOCK + 7);
        let sentinel = -12345.;
        for (offset, n, out_len) in [
            (0, 0, 0),
            (0, 0, 5),
            (0, 5, 0),
            (1, 7, 7),
            (3, 4, 3),
            (2, 9, 13),
            (1, BLOCK, BLOCK),
            (0, BLOCK + 1, BLOCK + 1),
            (5, 3 * BLOCK, 3 * BLOCK + 2),
            (0, 2 * BLOCK + 3, BLOCK - 1),
        ] {
            let input = &points[offset..offset + n];
            let mut storage = vec![sentinel; out_len + 2];
            // Start the output one f64 in, off any 32-byte boundary.
            // SAFETY: AVX2 detected on this CPU.
            unsafe { avx2_block(input, origin, normal, &mut storage[1..1 + out_len]) };
            let written = n.min(out_len);
            let expected: Vec<_> = input[..written]
                .iter()
                .map(|p| scalar(p, origin, normal))
                .collect();
            assert_same(&storage[1..1 + written], &expected);
            assert!(storage[1 + written..].iter().all(|&v| v == sentinel));
            assert_eq!(storage[0], sentinel);
        }
    }

    #[test]
    #[ignore = "same-host Release timing; not a performance assertion"]
    fn benchmark_coordinate_tiles() {
        use std::hint::black_box;
        use std::time::Instant;

        let supported = avx2_available();
        println!("avx2_available={supported}");
        for n in [10_000, 100_000, 1_000_000] {
            let points = cloud(n);
            let origin = [1.5, -2., 3.];
            let normal = [0.2, -0.8, 0.4];
            let expected: Vec<_> = points.iter().map(|p| scalar(p, origin, normal)).collect();
            let mut samples = [Vec::new(), Vec::new()];
            for trial in 0..21 {
                for offset in 0..2 {
                    let mode = (trial + offset) % 2;
                    let start = Instant::now();
                    let actual = distances_kernel(
                        black_box(&points),
                        origin,
                        normal,
                        &|| false,
                        mode == 1 && supported,
                    )
                    .unwrap();
                    let elapsed = start.elapsed().as_secs_f64() * 1e3;
                    assert_same(&actual, &expected);
                    samples[mode].push(elapsed);
                }
            }
            for (mode, values) in samples.iter_mut().enumerate() {
                values.sort_by(f64::total_cmp);
                let label = if mode == 0 || !supported {
                    "scalar"
                } else {
                    "packed_avx2"
                };
                println!(
                    "n={n} mode={label} p50_ms={:.6} p95_ms={:.6}",
                    values[10], values[19]
                );
            }
        }
    }

    #[test]
    fn public_plane_deviation_matches_original_expression() {
        let points = cloud(MIN_SIMD + 3);
        let plane = super::super::fit_plane(&points, &|| false).unwrap();
        let expected: Vec<_> = points
            .iter()
            .map(|p| scalar(p, plane.origin, plane.normal))
            .collect();
        let actual = super::super::plane_deviations(&points, &|| false).unwrap();
        assert_same(&actual, &expected);
        assert!(super::super::plane_deviations(&[[f64::NAN; 3]; 3], &|| false).is_err());
    }
}
