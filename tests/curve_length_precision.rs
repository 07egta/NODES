//! Regression for rational linear arc length: no quadrature of singularly concentrated speed.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes;
use nodes::kernel_bridge;
use nodes::model::{NodeKind, Value};
use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() <= tolerance, "{a} != {b} (tol {tolerance})");
}

fn rational_line(weights: [f64; 2]) -> CurveGeometry {
    CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [1., 0., 0.]],
            weights.to_vec(),
            vec![0., 0., 1., 1.],
        )
        .unwrap(),
    )
}

#[test]
fn extreme_positive_weights_do_not_hide_line_length() {
    for weights in [[1., 1e-12], [1e-12, 1.], [1., 1.]] {
        let g = rational_line(weights);
        let table = g.length_table(&|| false).unwrap();
        near(table.total(), 1., 1e-14);
        for f in [0.125, 0.5, 0.875] {
            let expected = f * weights[0] / ((1. - f) * weights[1] + f * weights[0]);
            let t = table.parameter(&g, f, &|| false).unwrap();
            near(t, expected, 2e-15);
        }
        assert!(table.parameter(&g, 0.5, &|| true).is_err());
    }
}

#[test]
fn linear_lengths_follow_trimmed_and_reversed_rational_spans() {
    let g = rational_line([0.25, 1.]);
    let g = g.subcurve(0.2, 0.8).unwrap().reversed();
    let a = g.point(0.).unwrap()[0];
    let b = g.point(1.).unwrap()[0];
    let table = g.length_table(&|| false).unwrap();
    near(table.total(), a - b, 1e-14);
    for f in [0., 0.25, 0.5, 0.75, 1.] {
        let t = table.parameter(&g, f * table.total(), &|| false).unwrap();
        near(g.point(t).unwrap()[0], a + f * (b - a), 1e-13);
    }
}

#[test]
fn polyline_length_and_inverse_follow_native_knot_spans() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [3., 0., 0.], [3., 4., 0.]],
            vec![1., 2., 4.],
            vec![0., 0., 0.125, 1., 1.],
        )
        .unwrap(),
    );
    let table = g.length_table(&|| false).unwrap();
    near(table.total(), 7., 1e-14);
    let t = table.parameter(&g, 3., &|| false).unwrap();
    near(t, 0.125, 1e-14);
    let t = table.parameter(&g, 5., &|| false).unwrap();
    near(g.point(t).unwrap()[1], 2., 1e-13);
    let reversed = g.reversed();
    let table = reversed.length_table(&|| false).unwrap();
    near(table.total(), 7., 1e-14);
    let t = table.parameter(&reversed, 2., &|| false).unwrap();
    near(reversed.point(t).unwrap()[1], 2., 1e-13);
}

fn marks(nurbs: NurbsCurve, step: f64) -> Vec<[f64; 3]> {
    let geometry = CurveGeometry::nurbs(nurbs);
    let curve = Value::Curve(Arc::new(
        kernel_bridge::curve_value(geometry, &|| false).unwrap(),
    ));
    curve_nodes::run_item(
        NodeKind::CurveDivideLength,
        &[&curve, &Value::Number(step)],
        &|| false,
    )
    .unwrap()
    .into_iter()
    .map(|value| match value {
        Value::Point(point) => point,
        _ => panic!("expected a point, got {value:?}"),
    })
    .collect()
}

fn line_marks(length: f64, step: f64) -> Vec<[f64; 3]> {
    marks(
        NurbsCurve::polyline(vec![[0.; 3], [length, 0., 0.]], false).unwrap(),
        step,
    )
}

#[test]
fn exact_decimal_intervals_mark_the_open_end_once() {
    for (len, step, count) in [(4.2, 1.4, 3), (8.4, 1.2, 7)] {
        let points = line_marks(len, step);
        assert_eq!(points.len(), count + 1, "{points:?}");
        assert_eq!(points[0], [0.; 3]);
        assert_eq!(points[count], [len, 0., 0.]);
    }
}

#[test]
fn nearby_real_remainder_is_preserved() {
    let points = line_marks(4.200_000_1, 1.4);
    assert_eq!(points.len(), 5);
    assert_eq!(points[4][0], 4.200_000_1);
    assert!((points[3][0] - 4.2).abs() < 1e-12);
    assert_eq!(line_marks(1., 1.4).len(), 2);
}

#[test]
fn closed_curve_does_not_repeat_its_seam_mark() {
    let points = marks(
        NurbsCurve::polyline(
            vec![[0., 0., 0.], [2.1, 0., 0.], [2.1, 2.1, 0.], [0., 2.1, 0.]],
            true,
        )
        .unwrap(),
        1.2,
    );
    assert_eq!(points.len(), 7, "{points:?}");
    assert_eq!(points[0], [0.; 3]);
    assert_ne!(points[6], points[0]);
}

// The literal r(t) = (t, t^2, t^3/3) has speed sqrt(1 + 4t^2 + t^4), not
// 1 + t^2.  Using y = t^2/sqrt(2) gives r'(t) = (1, sqrt(2)t, t^2), whose
// speed is 1 + t^2, so its [0, 1] arc length is exactly 4/3.
fn ordinary_cubic_nurbs(scale: f64, translation: [f64; 3]) -> NurbsCurve {
    let controls = [
        [0., 0., 0.],
        [1. / 3., 0., 0.],
        [2. / 3., FRAC_1_SQRT_2 / 3., 0.],
        [1., FRAC_1_SQRT_2, 1. / 3.],
    ];
    let points = controls
        .into_iter()
        .map(|p| {
            [
                translation[0] + scale * p[0],
                translation[1] + scale * p[1],
                translation[2] + scale * p[2],
            ]
        })
        .collect();
    NurbsCurve::new(3, points, vec![1.; 4], vec![0., 0., 0., 0., 1., 1., 1., 1.]).unwrap()
}

fn ordinary_cubic(scale: f64, translation: [f64; 3]) -> CurveGeometry {
    CurveGeometry::nurbs(ordinary_cubic_nurbs(scale, translation))
}

// A regular non-PH cubic: r(t) = (t^3/3 - t^2, t^2/2 - 2t, 0).
// r'(t) = (t - 2)(t, 1, 0), so on [0, 1] the speed is
// (2 - t) * sqrt(1 + t^2); the zero at t = 2 is outside the interval.
// Its exact length is
//   (1 + sqrt(2))/3 + asinh(1) = 1.686111441143908...
fn non_ph_cubic_nurbs(scale: f64, translation: [f64; 3]) -> NurbsCurve {
    let controls = [
        [0., 0., 0.],
        [0., -2. / 3., 0.],
        [-1. / 3., -7. / 6., 0.],
        [-2. / 3., -3. / 2., 0.],
    ];
    let points = controls
        .into_iter()
        .map(|p| {
            [
                translation[0] + scale * p[0],
                translation[1] + scale * p[1],
                translation[2] + scale * p[2],
            ]
        })
        .collect();
    NurbsCurve::new(3, points, vec![1.; 4], vec![0., 0., 0., 0., 1., 1., 1., 1.]).unwrap()
}

fn non_ph_cubic(scale: f64, translation: [f64; 3]) -> CurveGeometry {
    CurveGeometry::nurbs(non_ph_cubic_nurbs(scale, translation))
}

fn non_ph_expected(scale: f64) -> f64 {
    scale * ((1. + SQRT_2) / 3. + 1_f64.asinh())
}

#[test]
fn ordinary_unweighted_cubic_matches_analytic_arc_length() {
    let curve = ordinary_cubic(1., [0.; 3]);
    let t = 0.37;
    let point = curve.point(t).unwrap();
    near(point[0], t, 1e-12);
    near(point[1], FRAC_1_SQRT_2 * t * t, 1e-12);
    near(point[2], t * t * t / 3., 1e-12);

    let expected = 4. / 3.;
    near(
        curve.length_table(&|| false).unwrap().total(),
        expected,
        1e-9,
    );
    near(curve.length_value(&|| false).unwrap(), expected, 1e-9);
}

#[test]
fn ordinary_unweighted_cubic_survives_reversal_scale_and_translation() {
    for (scale, translation) in [
        (1., [0.; 3]),
        (2.5, [5., -3., 2.]),
        (0.125, [-11., 7., -2.]),
    ] {
        let curve = ordinary_cubic(scale, translation);
        let expected = 4. / 3. * scale;
        let tolerance = 1e-9 * expected.max(1.);
        near(
            curve.length_table(&|| false).unwrap().total(),
            expected,
            tolerance,
        );
        near(curve.length_value(&|| false).unwrap(), expected, tolerance);
        near(
            curve.reversed().length_value(&|| false).unwrap(),
            expected,
            tolerance,
        );
    }
}

#[test]
fn ordinary_unweighted_cubic_survives_nonuniform_knot_insertion() {
    let base = ordinary_cubic(1., [0.; 3]);
    let inserted = ordinary_cubic_nurbs(1., [0.; 3])
        .insert_knot(0.2)
        .unwrap()
        .insert_knot(0.55)
        .unwrap()
        .insert_knot(0.81)
        .unwrap();
    let curve = CurveGeometry::nurbs(inserted);
    let expected = 4. / 3.;
    near(
        curve.length_table(&|| false).unwrap().total(),
        expected,
        1e-9,
    );
    near(curve.length_value(&|| false).unwrap(), expected, 1e-9);

    let t = 0.43;
    let original = base.point(t).unwrap();
    let split = curve.point(t).unwrap();
    for axis in 0..3 {
        near(split[axis], original[axis], 1e-12);
    }
}

#[test]
fn ordinary_unweighted_non_ph_cubic_matches_analytic_arc_length() {
    let nurbs = non_ph_cubic_nurbs(1., [0.; 3]);
    assert_eq!(
        nurbs.control_points(),
        vec![
            [0., 0., 0.],
            [0., -2. / 3., 0.],
            [-1. / 3., -7. / 6., 0.],
            [-2. / 3., -3. / 2., 0.],
        ]
    );
    let curve = CurveGeometry::nurbs(nurbs);

    // These point checks pin the cubic control net against the analytic
    // parametrization at six parameters, including both endpoints.
    for t in [0., 0.25, 0.37, 0.5, 0.75, 1.] {
        let point = curve.point(t).unwrap();
        near(point[0], t * t * t / 3. - t * t, 1e-12);
        near(point[1], t * t / 2. - 2. * t, 1e-12);
        near(point[2], 0., 1e-12);
    }

    let expected = non_ph_expected(1.);
    near(
        curve.length_table(&|| false).unwrap().total(),
        expected,
        1e-9,
    );
    near(curve.length_value(&|| false).unwrap(), expected, 1e-9);
}

#[test]
fn ordinary_unweighted_non_ph_cubic_survives_reversal_scale_and_translation() {
    for (scale, translation) in [
        (1., [0.; 3]),
        (2.5, [5., -3., 2.]),
        (0.125, [-11., 7., -2.]),
    ] {
        let curve = non_ph_cubic(scale, translation);
        let expected = non_ph_expected(scale);
        let tolerance = 1e-9 * expected.max(1.);
        near(
            curve.length_table(&|| false).unwrap().total(),
            expected,
            tolerance,
        );
        near(curve.length_value(&|| false).unwrap(), expected, tolerance);
        near(
            curve.reversed().length_value(&|| false).unwrap(),
            expected,
            tolerance,
        );
    }
}

#[test]
fn ordinary_unweighted_non_ph_cubic_survives_nonuniform_knot_insertion() {
    let base = non_ph_cubic(1., [0.; 3]);
    let inserted = non_ph_cubic_nurbs(1., [0.; 3])
        .insert_knot(0.2)
        .unwrap()
        .insert_knot(0.55)
        .unwrap()
        .insert_knot(0.81)
        .unwrap();
    let curve = CurveGeometry::nurbs(inserted);
    let expected = non_ph_expected(1.);
    near(
        curve.length_table(&|| false).unwrap().total(),
        expected,
        1e-9,
    );
    near(curve.length_value(&|| false).unwrap(), expected, 1e-9);

    let t = 0.43;
    let original = base.point(t).unwrap();
    let split = curve.point(t).unwrap();
    for axis in 0..3 {
        near(split[axis], original[axis], 1e-12);
    }
}

fn ns_per_op(mut op: impl FnMut() -> f64, repeats: u32) -> f64 {
    let start = Instant::now();
    for _ in 0..repeats {
        black_box(op());
    }
    start.elapsed().as_secs_f64() * 1e9 / f64::from(repeats)
}

fn median_f64(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.total_cmp(b));
    values[values.len() / 2]
}

#[test]
#[ignore = "opt-in baseline diagnostic; same fallback; no speed claim; run explicitly in release mode"]
fn ordinary_unweighted_cubic_baseline_benchmark() {
    const REPEATS: u32 = 500;
    const SAMPLES: usize = 7;
    const WARMUP: u32 = 100;

    let cases = [
        ("ph", ordinary_cubic(1., [0.; 3]), 4. / 3.),
        ("non-ph", non_ph_cubic(1., [0.; 3]), non_ph_expected(1.)),
    ];

    for (name, curve, expected) in &cases {
        let legacy_total = curve.length_table(&|| false).unwrap().total();
        let scalar_total = curve.length_value(&|| false).unwrap();

        // Both routes currently use the same legacy table for these curves:
        // length_value falls through to length_table.  Warm up before timing.
        let _ = ns_per_op(|| curve.length_table(&|| false).unwrap().total(), WARMUP);
        let _ = ns_per_op(|| curve.length_value(&|| false).unwrap(), WARMUP);

        let mut legacy_samples = Vec::with_capacity(SAMPLES);
        let mut scalar_samples = Vec::with_capacity(SAMPLES);
        let mut legacy_first = true;
        for _ in 0..SAMPLES {
            // Alternate the measurement order to reduce drift.
            if legacy_first {
                legacy_samples.push(ns_per_op(
                    || curve.length_table(&|| false).unwrap().total(),
                    REPEATS,
                ));
                scalar_samples.push(ns_per_op(
                    || curve.length_value(&|| false).unwrap(),
                    REPEATS,
                ));
            } else {
                scalar_samples.push(ns_per_op(
                    || curve.length_value(&|| false).unwrap(),
                    REPEATS,
                ));
                legacy_samples.push(ns_per_op(
                    || curve.length_table(&|| false).unwrap().total(),
                    REPEATS,
                ));
            }
            legacy_first = !legacy_first;
        }

        eprintln!(
            "baseline curve={name} repeats={REPEATS} samples={SAMPLES} warmup={WARMUP} \
             fallback=length_value->length_table \
             expected={expected:.17} legacy_total={legacy_total:.17} \
             scalar_total={scalar_total:.17} totals_bit_equal={} \
             legacy_median_ns={:.1} scalar_median_ns={:.1} \
             note=baseline only; same fallback; no speed claim",
            legacy_total.to_bits() == scalar_total.to_bits(),
            median_f64(legacy_samples),
            median_f64(scalar_samples),
        );
    }
}

#[test]
fn rational_arc_matches_independent_arc_length_oracle() {
    let radius = 4.;
    let curve = NurbsCurve::new(
        2,
        vec![[radius, 0., 0.], [radius, radius, 0.], [0., radius, 0.]],
        vec![1., FRAC_1_SQRT_2, 1.],
        vec![0., 0., 0., 1., 1., 1.],
    )
    .unwrap();
    let points = marks(curve, 1.1);
    assert_eq!(points.len(), 7);
    for (point, distance) in points.iter().zip([0., 1.1, 2.2, 3.3, 4.4, 5.5, TAU]) {
        let angle = distance / radius;
        assert!((point[0] - radius * angle.cos()).abs() < 1e-9);
        assert!((point[1] - radius * angle.sin()).abs() < 1e-9);
        assert_eq!(point[2], 0.);
    }
}
