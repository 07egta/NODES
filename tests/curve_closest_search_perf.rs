//! Independent closest-search fixtures and an informational baseline benchmark.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve, Point3, norm, sub};
use std::{cell::Cell, f64::consts::TAU, hint::black_box, time::Instant};

struct Case {
    name: &'static str,
    curve: CurveGeometry,
    query: Point3,
    expected: f64,
    tolerance: f64,
}

fn narrow_span() -> Case {
    // Three cubic Bezier spans, with a short rational excursion in the middle.
    // Neither the uniform grid nor its neighboring knots see the excursion.
    let a = 129. / 256.;
    let b = a + 2_f64.powi(-18);
    let points = vec![
        [0., 0., 0.],
        [0., 10. / 3., 0.],
        [0., 20. / 3., 0.],
        [0., 10., 0.],
        [2., -10., 0.],
        [4., -10., 0.],
        [0., 10., 0.],
        [0., 20. / 3., 0.],
        [0., 10. / 3., 0.],
        [0., 0., 0.],
    ];
    let weights = vec![1., 1., 1., 1., 0.75, 2., 1., 1., 1., 1.];
    // Evaluate the independent rational Bernstein formula at local s = 3/8.
    let s = 0.375_f64;
    let u = 1. - s;
    let h = [u.powi(3), 3. * u * u * s * 0.75, 6. * u * s * s, s.powi(3)];
    let w = h.iter().sum::<f64>();
    let query = [
        (2. * h[1] + 4. * h[2]) / w,
        10. * (h[0] - h[1] - h[2] + h[3]) / w,
        0.,
    ];
    let curve = CurveGeometry::nurbs(
        NurbsCurve::new(
            3,
            points,
            weights,
            vec![0., 0., 0., 0., a, a, a, b, b, b, 1., 1., 1., 1.],
        )
        .unwrap(),
    );
    Case {
        name: "narrow rational cubic",
        curve,
        query,
        expected: 0.,
        tolerance: 2e-6,
    }
}

fn crossing() -> CurveGeometry {
    // x = 12u^2, y = 96u(u^2 - 1/16), u = t - 1/2.
    // The two branches cross at t = 1/4 and 3/4.
    CurveGeometry::nurbs(
        NurbsCurve::new(
            3,
            vec![[3., -9., 0.], [-1., 13., 0.], [-1., -13., 0.], [3., 9., 0.]],
            vec![1.; 4],
            vec![0., 0., 0., 0., 1., 1., 1., 1.],
        )
        .unwrap(),
    )
}

fn cases() -> Vec<Case> {
    let u = 0.247_f64 - 0.5;
    let angle = 0.003_f64;
    let circle = CurveGeometry::arc([0.; 3], [3., 0., 0.], [0., 3., 0.], 0., TAU).unwrap();
    vec![
        narrow_span(),
        Case {
            name: "self crossing tie",
            curve: crossing(),
            query: [0.75, 0., 2.],
            expected: 2.,
            tolerance: 1e-10,
        },
        Case {
            name: "off-grid crossing branch",
            curve: crossing(),
            query: [12. * u * u, 96. * u * (u * u - 1. / 16.), 0.],
            expected: 0.,
            tolerance: 1e-7,
        },
        Case {
            name: "closed seam",
            curve: circle,
            query: [4. * angle.cos(), 4. * angle.sin(), 0.],
            expected: 1.,
            tolerance: 1e-10,
        },
        Case {
            name: "open arc endpoint neighborhood",
            curve: CurveGeometry::arc([0.; 3], [3., 0., 0.], [0., 3., 0.], 0., TAU / 4.)
                .unwrap(),
            query: [3. * angle.cos(), 3. * angle.sin(), 0.],
            expected: 0.,
            tolerance: 1e-7,
        },
    ]
}

// Nonlinear closest search from the pinned main b6e1480. The baseline uses
// the exact same point evaluator as the candidate, not a sampled mesh.
fn legacy(curve: &CurveGeometry, query: Point3, calls: &Cell<usize>) -> f64 {
    let mut ts = curve.breaks();
    ts.extend((0..=128).map(|i| i as f64 / 128.));
    ts.sort_by(f64::total_cmp);
    ts.dedup();
    let dist = |t| {
        calls.set(calls.get() + 1);
        norm(sub(curve.point(t).unwrap(), query))
    };
    let ds: Vec<_> = ts.iter().map(|&t| dist(t)).collect();
    let mut best = (ts[0], ds[0]);
    for (i, &d) in ds.iter().enumerate() {
        if d < best.1 {
            best = (ts[i], d);
        }
        let left = i.saturating_sub(1);
        let right = (i + 1).min(ts.len() - 1);
        if d > ds[left] || d > ds[right] || d == ds[left] && d == ds[right] {
            continue;
        }
        let (mut a, mut b) = (ts[left], ts[right]);
        for _ in 0..36 {
            let x = a + (b - a) / 3.;
            let y = b - (b - a) / 3.;
            if dist(x) < dist(y) {
                b = y;
            } else {
                a = x;
            }
        }
        let t = (a + b) / 2.;
        let d = dist(t);
        if d < best.1 {
            best = (t, d);
        }
    }
    best.0
}

fn candidate(curve: &CurveGeometry, query: Point3, calls: &Cell<usize>) -> f64 {
    // The nonlinear implementation checks cancellation once per distance probe.
    curve
        .closest_parameter(query, &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap()
}

#[test]
fn analytic_distance_and_orientation_regressions() {
    for case in cases() {
        for curve in [case.curve.clone(), case.curve.reversed()] {
            let t = candidate(&curve, case.query, &Cell::new(0));
            assert!((0.0..=1.0).contains(&t));
            let point = curve.point(t).unwrap();
            let actual = norm(sub(point, case.query));
            assert!(
                (actual - case.expected).abs() <= case.tolerance,
                "{}: distance {actual}, expected {} at t={t}",
                case.name,
                case.expected
            );
            if case.name == "closed seam" {
                let expected = case.query.map(|coordinate| coordinate * 0.75);
                assert!(norm(sub(point, expected)) < 1e-6);
            }
            if case.name == "self crossing tie" {
                assert!((t - 0.25).abs() < 1e-6 || (t - 0.75).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn narrow_span_reproduction_and_refinement_work() {
    let case = narrow_span();
    let old_t = legacy(&case.curve, case.query, &Cell::new(0));
    assert!(norm(sub(case.curve.point(old_t).unwrap(), case.query)) > 1.);
    let curve = crossing();
    let query = [0.75, 0., 2.];
    let old = Cell::new(0);
    let new = Cell::new(0);
    legacy(&curve, query, &old);
    candidate(&curve, query, &new);
    assert!(new.get() < old.get(), "new={} old={}", new.get(), old.get());
}

#[test]
fn constrained_arc_endpoints_remain_candidates() {
    let curve = CurveGeometry::arc([0.; 3], [3., 0., 0.], [0., 3., 0.], 0., TAU / 4.).unwrap();
    let query = [4., -1., 0.];
    for (curve, expected) in [(curve.clone(), 0.), (curve.reversed(), 1.)] {
        let t = candidate(&curve, query, &Cell::new(0));
        assert_eq!(t, expected);
    }
}

#[test]
fn rejects_nonfinite_distance_and_honors_cancellation() {
    let curve = crossing();
    assert!(
        curve
            .closest_parameter([f64::MAX, f64::MAX, 0.], &|| false)
            .is_err()
    );
    let calls = Cell::new(0);
    assert!(
        curve
            .closest_parameter([0.7, 0., 2.], &|| {
                calls.set(calls.get() + 1);
                calls.get() > 129
            })
            .is_err()
    );
}

#[test]
#[ignore = "informational timing; run explicitly with --ignored --nocapture"]
fn closest_search_comparison() {
    for case in cases() {
        let old_calls = Cell::new(0);
        let new_calls = Cell::new(0);
        let old_t = legacy(&case.curve, case.query, &old_calls);
        let new_t = candidate(&case.curve, case.query, &new_calls);
        let error = |t| (norm(sub(case.curve.point(t).unwrap(), case.query)) - case.expected).abs();
        let start = Instant::now();
        for _ in 0..128 {
            black_box(legacy(&case.curve, case.query, &Cell::new(0)));
        }
        let old_time = start.elapsed().as_secs_f64() / 128.;
        let start = Instant::now();
        for _ in 0..128 {
            black_box(candidate(&case.curve, case.query, &Cell::new(0)));
        }
        let new_time = start.elapsed().as_secs_f64() / 128.;
        println!(
            "{}: distance_error old={:.3e} new={:.3e}; probes old={} new={}; us old={:.3} new={:.3}",
            case.name,
            error(old_t),
            error(new_t),
            old_calls.get(),
            new_calls.get(),
            old_time * 1e6,
            new_time * 1e6,
        );
    }
}
