//! Independent mathematical expectations and the pre-change scalar algorithm.
use super::*;
use crate::curve_geometry::{add, dot, norm};
use std::{cell::Cell, hint::black_box, time::Instant};

// Deliberately preserve the original independent searches and arithmetic.
// This is both the regression oracle for bitwise equivalence and a same-process
// benchmark baseline; it is not an alternate production evaluator.
fn legacy_deboor(p: usize, n: usize, k: &[f64], t: f64, control: impl Fn(usize) -> H) -> H {
    let s = if t == k[n] {
        n - 1
    } else {
        (k.partition_point(|x| *x <= t) - 1).clamp(p, n - 1)
    };
    let mut d = [[0.; 4]; MAX_DEGREE + 1];
    for (j, v) in d.iter_mut().take(p + 1).enumerate() {
        *v = control(s - p + j);
    }
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = s - p + j;
            let den = k[i + p - r + 1] - k[i];
            let alpha = if den == 0. { 0. } else { (t - k[i]) / den };
            d[j] = mix(d[j - 1], d[j], alpha);
        }
    }
    d[p]
}

fn legacy_point(curve: &NurbsCurve, t: f64) -> R<Point3> {
    let [a, b] = curve.domain();
    check_t(t, a, b)?;
    let h = legacy_deboor(curve.degree, curve.h.len(), &curve.knots, t, |j| curve.h[j]);
    checked(xyz(h).map(|x| x / h[3]))
}

fn legacy_derivatives(curve: &NurbsCurve, t: f64) -> R<[Point3; 3]> {
    let [a, b] = curve.domain();
    check_t(t, a, b)?;
    let p = curve.degree;
    let n = curve.h.len();
    let k = &curve.knots;
    let h = legacy_deboor(p, n, k, t, |j| curve.h[j]);
    let dh = legacy_deboor(p - 1, n - 1, &k[1..k.len() - 1], t, |j| {
        curve.first_control(j)
    });
    let ddh = if p >= 2 {
        legacy_deboor(p - 2, n - 2, &k[2..k.len() - 2], t, |j| {
            curve.second_control(j)
        })
    } else {
        [0.; 4]
    };
    let c = checked(xyz(h).map(|x| x / h[3]))?;
    let d = checked(sub(xyz(dh), scale(c, dh[3])).map(|x| x / h[3]))?;
    let dd = checked(sub(sub(xyz(ddh), scale(d, 2. * dh[3])), scale(c, ddh[3])).map(|x| x / h[3]))?;
    Ok([c, d, dd])
}

fn no_cancel() -> bool {
    false
}

fn fixture(degree: usize, count: usize) -> NurbsCurve {
    let controls: Vec<Point3> = (0..count)
        .map(|i| {
            let x = i as f64;
            [x * 0.125, (x * 0.31).sin(), (x * 0.07).cos()]
        })
        .collect();
    let weights = (0..count).map(|i| 0.25 + (i % 7) as f64).collect();
    NurbsCurve::new(
        degree,
        controls,
        weights,
        crate::curve_geometry::clamped_knots(count, degree),
    )
    .unwrap()
}

fn bits(p: Point3) -> [u64; 3] {
    p.map(f64::to_bits)
}

fn jet_bits(p: [Point3; 3]) -> [[u64; 3]; 3] {
    p.map(bits)
}

fn compare(curve: &NurbsCurve, params: &[f64]) {
    let batch = curve.points_at(params, &no_cancel).unwrap();
    let jets = curve.derivatives_at(params, &no_cancel).unwrap();
    assert_eq!(batch.len(), params.len());
    assert_eq!(jets.len(), params.len());
    for (i, &t) in params.iter().enumerate() {
        let point = legacy_point(curve, t).unwrap();
        let jet = legacy_derivatives(curve, t).unwrap();
        assert_eq!(bits(curve.point(t).unwrap()), bits(point), "t={t}");
        assert_eq!(bits(batch[i]), bits(point), "t={t}");
        assert_eq!(
            jet_bits(curve.derivatives(t).unwrap()),
            jet_bits(jet),
            "t={t}"
        );
        assert_eq!(jet_bits(jets[i]), jet_bits(jet), "t={t}");
    }
}

fn sample_parameters(curve: &NurbsCurve) -> Vec<f64> {
    let [a, b] = curve.domain();
    let mut params: Vec<f64> = (0..=256).map(|i| a + (b - a) * (i as f64 / 256.)).collect();
    for &k in curve.knots() {
        if k >= a && k <= b {
            params.push(k);
            if k > a {
                params.push(k.next_down());
            }
            if k < b {
                params.push(k.next_up());
            }
        }
    }
    params.sort_by(f64::total_cmp);
    params.dedup();
    let descending: Vec<_> = params.iter().rev().copied().collect();
    params.extend(descending);
    // Deterministic non-monotone jumps and duplicate endpoints.
    params.extend((0..=256).map(|i| a + (b - a) * (((i * 73) % 257) as f64 / 256.)));
    params.extend([a, a, b, b]);
    params
}

#[test]
fn every_degree_matches_old_evaluation_bits() {
    for degree in 1..=MAX_DEGREE {
        for count in [degree + 1, degree * 2 + 5, 257] {
            let curve = fixture(degree, count);
            compare(&curve, &sample_parameters(&curve));
        }
    }
    for degree in [1, 3, 6, 12] {
        let curve = fixture(degree, 8193);
        // Full-size curve; sample both near and far spans without an enormous
        // debug-test runtime.
        let params: Vec<f64> = (0..=1024).map(|i| i as f64 / 1024.).collect();
        compare(&curve, &params);
        let descending: Vec<_> = params.iter().rev().copied().collect();
        compare(&curve, &descending);
    }
}

#[test]
fn repeated_knots_shifted_domain_and_periodic_seam() {
    let curve = NurbsCurve::new(
        2,
        vec![
            [0., 0., 0.],
            [1., 3., 0.],
            [2., 1., 0.],
            [2., 4., 1.],
            [8., 1., 0.],
        ],
        vec![1., 0.75, 2., 0.5, 1.],
        vec![5., 5., 5., 5.25, 5.25, 8., 8., 8.],
    )
    .unwrap();
    compare(&curve, &sample_parameters(&curve));
    // At the interior repeated knot the right-hand derivative is used.
    let t = 5.25;
    let jet = curve.derivatives(t).unwrap();
    let expected = scale(sub([2., 4., 1.], [2., 1., 0.]), 2. * 0.5 / (2. * (8. - t)));
    assert!(norm(sub(jet[1], expected)) < 1e-12);
    for degree in [1, 2, 3, 6, 12] {
        let p: Vec<Point3> = (0..degree + 5)
            .map(|i| [i as f64, (i as f64).sin(), 0.])
            .collect();
        let c = NurbsCurve::uniform(p, degree, true).unwrap();
        compare(&c, &sample_parameters(&c));
    }
}

#[test]
fn analytic_polynomial_rational_line_and_circle() {
    let parameters: Vec<f64> = (0..=1024).map(|i| i as f64 / 1024.).collect();
    let parabola = NurbsCurve::bezier(vec![[0., 0., 0.], [1., 0., 0.], [2., 1., 0.]]).unwrap();
    let line = NurbsCurve::new(
        1,
        vec![[0.; 3], [12., 0., 0.]],
        vec![1., 3.],
        vec![0., 0., 1., 1.],
    )
    .unwrap();
    let circle = NurbsCurve::new(
        2,
        vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        vec![1., 0.5_f64.sqrt(), 1.],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let p = parabola.derivatives_at(&parameters, &no_cancel).unwrap();
    let l = line.derivatives_at(&parameters, &no_cancel).unwrap();
    let c = circle.derivatives_at(&parameters, &no_cancel).unwrap();
    for (i, &t) in parameters.iter().enumerate() {
        assert!(norm(sub(p[i][0], [2. * t, t * t, 0.])) < 1e-13);
        assert!(norm(sub(p[i][1], [2., 2. * t, 0.])) < 1e-13);
        assert!(norm(sub(p[i][2], [0., 2., 0.])) < 1e-13);
        let w = 1. + 2. * t;
        assert!((l[i][0][0] - 36. * t / w).abs() < 1e-12);
        assert!((l[i][1][0] - 36. / w.powi(2)).abs() < 1e-12);
        assert!((l[i][2][0] + 144. / w.powi(3)).abs() < 1e-11);
        let [point, d, dd] = c[i];
        assert!((dot(point, point) - 1.).abs() < 1e-13);
        assert!(dot(point, d).abs() < 1e-12);
        assert!((dot(point, dd) + dot(d, d)).abs() < 1e-11);
    }
    for degree in 1..=MAX_DEGREE {
        let controls = (0..=degree)
            .map(|i| add([10., 0., 0.], [i as f64 / degree as f64, 0., 0.]))
            .collect();
        let curve = NurbsCurve::bezier(controls).unwrap();
        for (&t, [p, d, dd]) in parameters
            .iter()
            .zip(curve.derivatives_at(&parameters, &no_cancel).unwrap())
        {
            assert!(norm(sub(p, [10. + t, 0., 0.])) < 1e-12);
            assert!(norm(sub(d, [1., 0., 0.])) < 1e-12);
            assert!(norm(dd) < 1e-11);
        }
    }
}

#[test]
fn degenerate_and_invalid_inputs_keep_scalar_semantics() {
    let stationary = NurbsCurve::bezier(vec![[0.; 3]; 13]).unwrap();
    compare(&stationary, &[0., 0.5, 1., 0.5, 0.]);
    let curve = fixture(3, 9);
    assert!(curve.points_at(&[], &no_cancel).unwrap().is_empty());
    assert!(curve.derivatives_at(&[], &no_cancel).unwrap().is_empty());
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 1.1] {
        assert_eq!(
            curve.points_at(&[0., invalid, 1.], &no_cancel).unwrap_err(),
            curve.point(invalid).unwrap_err()
        );
        assert_eq!(
            curve
                .derivatives_at(&[0., invalid, 1.], &no_cancel)
                .unwrap_err(),
            curve.derivatives(invalid).unwrap_err()
        );
    }
    for narrow in [1e-150, 1e-160, 1e-300] {
        let c = NurbsCurve::new(
            2,
            vec![[0.; 3], [4., 3., 0.], [12., 0., 0.]],
            vec![1.; 3],
            vec![0., 0., 0., narrow, narrow, narrow],
        )
        .unwrap();
        let t = narrow * 0.5;
        assert_eq!(
            c.derivatives(t).map(jet_bits),
            legacy_derivatives(&c, t).map(jet_bits)
        );
        assert_eq!(
            c.derivatives_at(&[t], &no_cancel).map(|v| jet_bits(v[0])),
            legacy_derivatives(&c, t).map(jet_bits)
        );
        assert_eq!(
            bits(c.point(t).unwrap()),
            bits(legacy_point(&c, t).unwrap())
        );
    }
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() >= 3
    };
    assert!(curve.points_at(&[0., 0.5, 1.], &cancel).is_err());
    calls.set(0);
    assert!(curve.derivatives_at(&[0., 0.5, 1.], &cancel).is_err());
    assert!(curve.points_at(&[], &|| true).is_err());
}

fn median_ns_per_point<T>(count: usize, mut evaluate: impl FnMut() -> T) -> f64 {
    // A warmup, followed by three measured complete output vectors.
    drop(black_box(evaluate()));
    let mut elapsed = [0.; 3];
    for value in &mut elapsed {
        let start = Instant::now();
        let result = black_box(evaluate());
        *value = start.elapsed().as_secs_f64() * 1e9 / count as f64;
        drop(result);
    }
    elapsed.sort_by(f64::total_cmp);
    elapsed[1]
}

#[test]
#[ignore = "explicit release-mode timing; not a CI timing threshold"]
fn benchmark_native_curve_evaluation() {
    println!(
        "degree,controls,samples,order,legacy_point_ns,scalar_point_ns,batch_point_ns,legacy_jet_ns,scalar_jet_ns,batch_jet_ns"
    );
    for degree in [1, 2, 3, 6, 12] {
        for count in [degree + 1, 64, 8193] {
            let curve = fixture(degree, count);
            for size in [1024, 100_000] {
                let sorted: Vec<f64> = (0..size).map(|i| i as f64 / (size - 1) as f64).collect();
                let jumped: Vec<f64> = (0..size)
                    .map(|i| ((i * 73) % size) as f64 / (size - 1) as f64)
                    .collect();
                for (order, params) in [("sorted", &sorted), ("jumped", &jumped)] {
                    let old_point = median_ns_per_point(size, || {
                        params
                            .iter()
                            .map(|&t| legacy_point(&curve, t).unwrap())
                            .collect::<Vec<_>>()
                    });
                    let scalar_point = median_ns_per_point(size, || {
                        params
                            .iter()
                            .map(|&t| curve.point(t).unwrap())
                            .collect::<Vec<_>>()
                    });
                    let batch_point = median_ns_per_point(size, || {
                        curve.points_at(black_box(params), &no_cancel).unwrap()
                    });
                    let old_jet = median_ns_per_point(size, || {
                        params
                            .iter()
                            .map(|&t| legacy_derivatives(&curve, t).unwrap())
                            .collect::<Vec<_>>()
                    });
                    let scalar_jet = median_ns_per_point(size, || {
                        params
                            .iter()
                            .map(|&t| curve.derivatives(t).unwrap())
                            .collect::<Vec<_>>()
                    });
                    let batch_jet = median_ns_per_point(size, || {
                        curve.derivatives_at(black_box(params), &no_cancel).unwrap()
                    });
                    println!(
                        "{degree},{count},{size},{order},{old_point:.2},{scalar_point:.2},{batch_point:.2},{old_jet:.2},{scalar_jet:.2},{batch_jet:.2}"
                    );
                }
            }
        }
    }
}
