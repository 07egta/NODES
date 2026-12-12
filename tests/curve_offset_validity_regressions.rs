//! Independent public-node regression fixtures for nonzero XY miter validity.

use nodes::curve_geometry::{self as cg, Point3};
use nodes::curve_nodes;
use nodes::model::{Curve, NodeKind, Value};
use std::{cell::Cell, hint::black_box, sync::Arc, time::Instant};

fn points(xy: &[[f64; 2]]) -> Vec<Point3> {
    xy.iter().map(|p| [p[0], p[1], 7.]).collect()
}

fn preview(
    p: &[Point3],
    closed: bool,
    d: f64,
    cancel: &dyn Fn() -> bool,
) -> Result<Arc<Curve>, String> {
    let input = Value::Curve(Arc::new(Curve {
        points: p.to_vec(),
        closed,
        geometry: None,
    }));
    let distance = Value::Number(d);
    let out = curve_nodes::run_item(NodeKind::CurveOffsetPreview, &[&input, &distance], cancel)?;
    let [Value::Curve(c)] = out.as_slice() else {
        panic!("expected one curve");
    };
    assert_eq!(c.closed, closed);
    assert!(c.geometry.is_none());
    Ok(Arc::clone(c))
}

fn check(c: &Curve, xy: &[[f64; 2]]) {
    assert_eq!(c.points.len(), xy.len());
    for (p, q) in c.points.iter().zip(points(xy)) {
        assert!(cg::norm(cg::sub(*p, q)) < 1e-10, "{p:?} != {q:?}");
    }
}

#[test]
fn acute_miter_keeps_analytic_corner_or_refuses_reversal() {
    let p = points(&[[0., 0.], [5., 0.], [1., 2.]]);
    let d = 0.2;
    let root = 5_f64.sqrt();
    check(
        &preview(&p, false, d, &|| false).unwrap(),
        &[
            [0., d],
            [5. - d * (2. + root), d],
            [1. - d / root, 2. - 2. * d / root],
        ],
    );
    assert!(preview(&p, false, 3., &|| false).is_err());
}

#[test]
fn short_edge_can_survive_but_hairpin_cannot_reverse() {
    let s = points(&[[0., 0.], [5., 0.], [5., 0.1], [10., 0.1]]);
    check(
        &preview(&s, false, 1., &|| false).unwrap(),
        &[[0., 1.], [4., 1.], [4., 1.1], [10., 1.1]],
    );
    let u = points(&[[0., 0.], [5., 0.], [5., 0.125], [0., 0.125]]);
    assert!(preview(&u, false, 0.0625, &|| false).is_err());
    assert!(preview(&u, false, 0.1, &|| false).is_err());
    assert!(preview(&u, false, -0.1, &|| false).is_ok());
}

#[test]
fn concave_closed_chain_keeps_seam_and_rejects_eroded_arms() {
    let mut l = points(&[[0., 0.], [8., 0.], [8., 3.], [3., 3.], [3., 8.], [0., 8.]]);
    let expected = [
        [0.5, 0.5],
        [7.5, 0.5],
        [7.5, 2.5],
        [2.5, 2.5],
        [2.5, 7.5],
        [0.5, 7.5],
    ];
    check(&preview(&l, true, 0.5, &|| false).unwrap(), &expected);
    assert!(preview(&l, true, 1.5, &|| false).is_err());
    assert!(preview(&l, true, 2., &|| false).is_err());
    l.reverse();
    let mut reverse = expected;
    reverse.reverse();
    check(&preview(&l, true, -0.5, &|| false).unwrap(), &reverse);
}

#[test]
fn nonadjacent_contact_and_crossing_with_forward_edges_are_refused() {
    let p = points(&[
        [0., 0.],
        [10., 0.],
        [10., 10.],
        [6., 10.],
        [6., 2.],
        [2., 2.],
    ]);
    check(
        &preview(&p, false, 0.5, &|| false).unwrap(),
        &[
            [0., 0.5],
            [9.5, 0.5],
            [9.5, 9.5],
            [6.5, 9.5],
            [6.5, 1.5],
            [2., 1.5],
        ],
    );
    // At d=1, edge 3 ends on edge 0. At d=1.25, it crosses
    // edge 0 at (7.25, 1.25), while every carrier still points forward.
    for d in [1., 1.25] {
        let stock = stock_miter(&p, false, d);
        for (a, b) in p.windows(2).zip(stock.windows(2)) {
            assert!(cg::dot(cg::sub(a[1], a[0]), cg::sub(b[1], b[0])) > 0.);
        }
        let error = preview(&p, false, d, &|| false).unwrap_err();
        assert!(error.contains("自己"), "{error}");
    }
}

#[test]
fn unrepresentable_shift_is_not_reported_as_success() {
    let p = points(&[[1e16, 1e16], [1e16 + 16., 1e16]]);
    assert!(preview(&p, false, 0.1, &|| false).is_err());
    check(
        &preview(&p, false, 4., &|| false).unwrap(),
        &[[1e16, 1e16 + 4.], [1e16 + 16., 1e16 + 4.]],
    );
}

#[test]
fn validation_observes_cancellation_after_miter_generation() {
    let p: Vec<_> = (0..128).map(|i| [f64::from(i), 0., 7.]).collect();
    let calls = Cell::new(0);
    let cancel = || {
        calls.set(calls.get() + 1);
        calls.get() > p.len() + 4
    };
    assert!(preview(&p, false, 0.1, &cancel).is_err());
    assert!(calls.get() > p.len() + 4);
}

// The pinned main's miter arithmetic, without the new validity pass. Used
// only to compare successful coordinates and time the added checks.
fn stock_miter(p: &[Point3], closed: bool, d: f64) -> Vec<Point3> {
    let normal = |a, b| {
        let u = cg::unit(cg::sub(b, a)).unwrap();
        [-u[1], u[0], 0.]
    };
    let n = p.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let shift = if !closed && i == 0 {
            cg::scale(normal(p[0], p[1]), d)
        } else if !closed && i + 1 == n {
            cg::scale(normal(p[n - 2], p[n - 1]), d)
        } else {
            let a = normal(p[(i + n - 1) % n], p[i]);
            let b = normal(p[i], p[(i + 1) % n]);
            let den = 1. + cg::dot(a, b);
            assert!(den >= 0.02);
            cg::scale(cg::add(a, b), d / den)
        };
        out.push(cg::add(p[i], shift));
    }
    out
}

#[test]
#[ignore = "opt-in timing; run release with --ignored --nocapture"]
fn compare_stock_and_checked_miter_timing() {
    for n in [128, 1024, 4096] {
        let p: Vec<_> = (0..n)
            .map(|i| {
                let x = f64::from(i);
                [x, (x * 0.01).sin(), 7.]
            })
            .collect();
        let d = 0.2;
        let stock = stock_miter(&p, false, d);
        assert_eq!(preview(&p, false, d, &|| false).unwrap().points, stock);
        let input = Value::Curve(Arc::new(Curve {
            points: p.clone(),
            closed: false,
            geometry: None,
        }));
        let distance = Value::Number(d);
        let args = [&input, &distance];
        let iterations = 200;
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(stock_miter(black_box(&p), false, d));
        }
        let old = start.elapsed();
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(
                curve_nodes::run_item(NodeKind::CurveOffsetPreview, black_box(&args), &|| false)
                    .unwrap(),
            );
        }
        let new = start.elapsed();
        eprintln!(
            "{n} points, {iterations} runs: stock arithmetic={old:?}, checked public node={new:?}"
        );
    }
}
