//! Analytic contracts for the five existing circle/arc nodes (not a GH runtime oracle).
//! GH1 component references:
//! https://grasshopperdocs.com/components/grasshoppercurve/circleCNR.html
//! https://grasshopperdocs.com/components/grasshoppercurve/circle3Pt.html
//! https://grasshopperdocs.com/components/grasshoppercurve/arc.html
//! https://grasshopperdocs.com/components/grasshoppercurve/arc3Pt.html
//! RhinoCommon Circle/Arc: positive radius, orthonormal plane, radians.
//! NODES XY Arc retains its degree-valued start/signed sweep and +/-360 extension.
//! A rational NURBS parameter is NOT generally proportional to polar angle.
//! Do not use preview points as the sole geometric oracle.

use nodes::curve_geometry::CurveGeometry;
use nodes::curve_nodes::run_item;
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeKind as K, Value};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

type P = [f64; 3];
const XY: P = [0., 0., 1.];
const EPS: f64 = 1e-8;

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(p: P) -> f64 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn near(actual: f64, expected: f64, tol: f64) {
    assert!(
        (actual - expected).abs() <= tol,
        "{actual:.16e} != {expected:.16e} (tol {tol:.3e})"
    );
}

fn near_point(actual: P, expected: P) {
    near(norm(sub(actual, expected)), 0., EPS);
}

fn generate(kind: K, values: &[Value]) -> Result<Arc<Curve>, String> {
    let args: Vec<_> = values.iter().collect();
    let output = run_item(kind, &args, &|| false)?;
    assert_eq!(output.len(), 1, "{kind:?}");
    match &output[0] {
        Value::Curve(c) => Ok(Arc::clone(c)),
        other => panic!("{kind:?}: expected Curve, got {other:?}"),
    }
}

fn cnr(center: P, normal: P, radius: f64, segments: f64) -> Result<Arc<Curve>, String> {
    generate(
        K::CurveCircleCnr,
        &[
            Value::Point(center),
            Value::Point(normal),
            Value::Number(radius),
            Value::Number(segments),
        ],
    )
}

fn xy_arc(center: P, radius: f64, start: f64, sweep: f64) -> Result<Arc<Curve>, String> {
    generate(
        K::CurveArc,
        &[
            Value::Point(center),
            Value::Number(radius),
            Value::Number(start),
            Value::Number(sweep),
            Value::Number(16.),
        ],
    )
}

fn three(kind: K, a: P, b: P, c: P) -> Result<Arc<Curve>, String> {
    generate(
        kind,
        &[
            Value::Point(a),
            Value::Point(b),
            Value::Point(c),
            Value::Number(8.),
        ],
    )
}

fn geom(curve: &Curve) -> &CurveGeometry {
    let g = curve.geometry.as_ref().expect("native exact geometry");
    assert_eq!(g.as_nurbs().expect("rational conic").degree(), 2);
    g
}

fn signed_angle(a: P, b: P, unit_normal: P) -> f64 {
    dot(cross(a, b), unit_normal).atan2(dot(a, b))
}

fn check_locus(curve: &Curve, center: P, unit_normal: P, radius: f64, sweep: f64) {
    let g = geom(curve);
    let closed = sweep.abs() == TAU;
    assert_eq!(curve.closed, closed);
    assert_eq!(g.closed().unwrap(), closed);
    assert!(curve.points.len() >= 2);
    // Independently test both exact geometry and the display cache.
    for p in (0..=64)
        .map(|j| g.point(f64::from(j) / 64.).unwrap())
        .chain(curve.points.iter().copied())
    {
        let d = sub(p, center);
        near(dot(d, unit_normal), 0., EPS);
        near(norm(d), radius, EPS);
    }

    // Accumulate signed polar increments, not parameter increments.
    // This distinguishes a major arc from its minor complement and checks direction.
    let mut previous = sub(g.point(0.).unwrap(), center);
    let mut total = 0.;
    for j in 1..=64 {
        let next = sub(g.point(f64::from(j) / 64.).unwrap(), center);
        let delta = signed_angle(previous, next, unit_normal);
        assert!(delta * sweep > 0., "wrong traversal at sample {j}: {delta}");
        total += delta;
        previous = next;
    }
    near(total, sweep, EPS);
    near(
        g.length_value(&|| false).unwrap(),
        radius * sweep.abs(),
        1e-7 * radius.max(1.),
    );
    near_point(curve.points[0], g.point(0.).unwrap());
    if closed {
        near_point(g.point(1.).unwrap(), g.point(0.).unwrap());
    } else {
        near_point(*curve.points.last().unwrap(), g.point(1.).unwrap());
    }
}

#[test]
fn legacy_xy_circle_uses_graph_evaluator_and_preserves_display_count() {
    let mut graph = Graph::default();
    let id = graph.add(K::Circle, [0.; 2]).unwrap();
    let mut evaluator = Evaluator::default();
    let mut first = None;
    for segments in [8., 64.] {
        graph
            .node_mut(id)
            .unwrap()
            .params
            .extend([("radius".into(), 5.), ("segments".into(), segments)]);
        let evaluation = evaluator.evaluate(&graph, &|| false);
        let tree = evaluation.outputs[&id].as_ref().unwrap();
        assert_eq!(tree.item_count(), 1);
        let Value::Curve(c) = &tree.branches.values().next().unwrap()[0] else {
            panic!("expected circle");
        };
        assert_eq!(c.points.len(), segments as usize);
        check_locus(c, [0.; 3], XY, 5., TAU);
        near_point(geom(c).point(0.).unwrap(), [5., 0., 0.]);
        near_point(geom(c).point(0.25).unwrap(), [0., 5., 0.]);
        if let Some(previous) = &first {
            assert_eq!(geom(c), previous);
        }
        first = Some(geom(c).clone());
    }
}

#[test]
fn center_normal_circle_on_offset_tilted_plane() {
    let center = [11., -7., 4.];
    let normal = [3., 4., 0.];
    let unit = [0.6, 0.8, 0.];
    let sparse = cnr(center, normal, 5., 8.).unwrap();
    let dense = cnr(center, normal, 5., 96.).unwrap();
    check_locus(&sparse, center, unit, 5., TAU);
    check_locus(&dense, center, unit, 5., TAU);
    assert_eq!(geom(&sparse), geom(&dense));
    assert!(dense.points.len() > sparse.points.len());

    let reversed = cnr(center, [-3., -4., 0.], 5., 8.).unwrap();
    check_locus(&reversed, center, unit, 5., -TAU);
    // No GH seam convention is assumed for a center/normal-only input.
    let yz = cnr(center, [2., 0., 0.], 5., 8.).unwrap();
    check_locus(&yz, center, [1., 0., 0.], 5., TAU);
}

#[test]
fn three_point_circle_preserves_first_point_and_orientation() {
    let center = [11., -7., 4.];
    // Exact radius 5 with orthogonal radial axes (3,4,0) and (0,0,5).
    let a = [14., -3., 4.];
    let b = [11., -7., 9.];
    let c = [8., -11., 4.];
    let n = [0.8, -0.6, 0.];
    for (p, q, r, sweep) in [(a, b, c, TAU), (a, c, b, -TAU)] {
        let circle = three(K::CurveCircleThree, p, q, r).unwrap();
        check_locus(&circle, center, n, 5., sweep);
        near_point(geom(&circle).point(0.).unwrap(), a);
        near_point(geom(&circle).point(1.).unwrap(), a);
        // The other two authored points are exact quarter-turn stations.
        let b_t = if sweep > 0. { 0.25 } else { 0.75 };
        near_point(geom(&circle).point(b_t).unwrap(), b);
        near_point(geom(&circle).point(0.5).unwrap(), c);
    }
}

fn polar_xy(center: P, radius: f64, degrees: f64) -> P {
    let angle = degrees * PI / 180.;
    [
        center[0] + radius * angle.cos(),
        center[1] + radius * angle.sin(),
        center[2],
    ]
}

#[test]
fn xy_arc_degree_conversion_endpoints_and_signed_sweep() {
    let center = [-3., 8., 6.];
    for (start, sweep) in [
        (30., 90.),
        (270., 135.),
        (45., -90.),
        (-30., -270.),
        (360., 359.),
        (-360., -359.),
        (30., 360.),
        (30., -360.),
    ] {
        let arc = xy_arc(center, 7., start, sweep).unwrap();
        check_locus(&arc, center, XY, 7., sweep.to_radians());
        near_point(geom(&arc).point(0.).unwrap(), polar_xy(center, 7., start));
        near_point(
            geom(&arc).point(1.).unwrap(),
            polar_xy(center, 7., start + sweep),
        );
    }
}

#[test]
fn three_point_arc_preserves_major_minor_and_reversed_traversal() {
    let center = [11., -7., 4.];
    let a = [14., -3., 4.];
    let b = [8., -11., 4.];
    let c = [11., -7., 9.];
    let n = [0.8, -0.6, 0.];
    for (start, middle, end, sweep, middle_angle) in [
        (a, b, c, -1.5 * PI, PI),
        (c, b, a, 1.5 * PI, PI / 2.),
        (a, c, b, PI, PI / 2.),
    ] {
        let arc = three(K::CurveArcThree, start, middle, end).unwrap();
        check_locus(&arc, center, n, 5., sweep);
        let g = geom(&arc);
        near_point(g.point(0.).unwrap(), start);
        near_point(g.point(1.).unwrap(), end);
        // Recover the interior station by its signed polar angle. Do not
        // assume the input B is the midpoint or that t equals angle/sweep.
        let radial = sub(start, center);
        let mut lo = 0.;
        let mut hi = 1.;
        for _ in 0..48 {
            let t = (lo + hi) * 0.5;
            let angle = signed_angle(radial, sub(g.point(t).unwrap(), center), n);
            let progress = (angle * sweep.signum()).rem_euclid(TAU);
            if progress < middle_angle {
                lo = t;
            } else {
                hi = t;
            }
        }
        near_point(g.point((lo + hi) * 0.5).unwrap(), middle);
    }
}

#[test]
fn radius_and_angle_degeneracies_are_rejected() {
    for radius in [0., -0., -5., f64::NAN, f64::INFINITY] {
        assert!(cnr([0.; 3], XY, radius, 8.).is_err(), "radius {radius}");
        assert!(xy_arc([0.; 3], radius, 0., 90.).is_err(), "radius {radius}");
    }
    for sweep in [0., -0., 361., -361., f64::NAN, f64::INFINITY] {
        assert!(xy_arc([0.; 3], 5., 0., sweep).is_err(), "sweep {sweep}");
    }
    for start in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(xy_arc([0.; 3], 5., start, 90.).is_err(), "start {start}");
    }
    for normal in [[0.; 3], [f64::NAN, 0., 1.], [0., f64::INFINITY, 0.]] {
        assert!(cnr([0.; 3], normal, 5., 8.).is_err(), "normal {normal:?}");
    }
    let bad_center = [0., 0., f64::INFINITY];
    assert!(cnr(bad_center, XY, 5., 8.).is_err());
    assert!(xy_arc(bad_center, 5., 0., 90.).is_err());
}

#[test]
fn three_point_nodes_reject_repeated_collinear_and_nonfinite_points() {
    let a = [0.; 3];
    let b = [1., 0., 0.];
    let c = [0., 1., 0.];
    for kind in [K::CurveCircleThree, K::CurveArcThree] {
        for (p, q, r) in [
            (a, a, c),
            (a, b, a),
            (a, b, b),
            (a, b, [2., 0., 0.]),
            (a, b, [2., 1e-15, 0.]),
            ([f64::NAN, 0., 0.], b, c),
            (a, [0., f64::INFINITY, 0.], c),
            (a, b, [0., 0., f64::NEG_INFINITY]),
        ] {
            assert!(
                three(kind, p, q, r).is_err(),
                "{kind:?} accepted {p:?}, {q:?}, {r:?}"
            );
        }
    }
}
