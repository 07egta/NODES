//! Existing circle/arc node contracts. Analytic oracle; no Rhino executable or new node kinds.
//! GH1: https://grasshopperdocs.com/components/grasshoppercurve/circleCNR.html
//! https://grasshopperdocs.com/components/grasshoppercurve/circle3Pt.html
//! https://grasshopperdocs.com/components/grasshoppercurve/arc3Pt.html
//! RhinoCommon: https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.arc/
//! https://developer.rhino3d.com/api/rhinocommon/type/rhino.geometry.circle/
//! NODES XY adapters take degrees; GH Arc takes a plane and angle domain.
//! NURBS parameters are not angles; only endpoints and symmetric stations are
//! compared with specific angles. Interior samples check the circle locus.
//! GH2 Circle From Normal has an unspecified seam; do not require a GH seam.

use nodes::curve_geometry::CurveGeometry;
use nodes::engine::Evaluator;
use nodes::model::{Curve, Graph, NodeKind as K, Value};
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};

type P = [f64; 3];
const CENTER: P = [4., -2., 7.];
const A: P = [4., 3., 7.];
const B: P = [4., -2., 12.];
const C: P = [4., -7., 7.];
const D: P = [4., -2., 2.];

fn run(k: K, values: &[Value]) -> Result<Arc<Curve>, String> {
    let args: Vec<_> = values.iter().collect();
    let values = match k {
        K::ArcCurve => nodes::nodes_shape::run_item(k, &args, &|| false),
        K::ArcStartEndTangent => nodes::gh_curve_surface::run_item(k, &args, &|| false),
        _ => nodes::curve_nodes::run_item(k, &args, &|| false),
    }?;
    assert_eq!(values.len(), 1);
    match &values[0] {
        Value::Curve(c) => Ok(c.clone()),
        _ => panic!("expected curve"),
    }
}

fn cnr(c: P, n: P, r: f64, seg: f64) -> Result<Arc<Curve>, String> {
    run(
        K::CurveCircleCnr,
        &[
            Value::Point(c),
            Value::Point(n),
            Value::Number(r),
            Value::Number(seg),
        ],
    )
}

fn three(k: K, a: P, b: P, c: P) -> Result<Arc<Curve>, String> {
    run(
        k,
        &[
            Value::Point(a),
            Value::Point(b),
            Value::Point(c),
            Value::Number(24.),
        ],
    )
}

fn xy(r: f64, start: f64, sweep: f64, seg: f64) -> Result<Arc<Curve>, String> {
    run(
        K::CurveArc,
        &[
            Value::Point(CENTER),
            Value::Number(r),
            Value::Number(start),
            Value::Number(sweep),
            Value::Number(seg),
        ],
    )
}

fn legacy(r: f64, start: f64, end: f64, seg: f64) -> Result<Arc<Curve>, String> {
    run(K::ArcCurve, &[r, start, end, seg].map(Value::Number))
}

fn sed(a: P, c: P, tangent: P) -> Result<Arc<Curve>, String> {
    run(K::ArcStartEndTangent, &[a, c, tangent].map(Value::Point))
}

fn exact(c: &Curve) -> &CurveGeometry {
    let g = c.geometry.as_ref().expect("native rational curve required");
    assert_eq!(g.as_nurbs().unwrap().degree(), 2);
    g
}

fn sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}

fn norm(a: P) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn near(a: f64, b: f64, eps: f64) {
    assert!(
        a.is_finite() && b.is_finite() && (a - b).abs() <= eps,
        "actual={a}, expected={b}, tolerance={eps}"
    );
}

fn point_near(a: P, b: P) {
    near(norm(sub(a, b)), 0., 1e-8);
}

fn locus(c: &Curve, center: P, normal: P, r: f64, closed: bool) {
    let g = exact(c);
    assert_eq!(c.closed, closed);
    assert_eq!(g.closed().unwrap(), closed);
    assert_eq!(g.domain(), [0., 1.]);
    let check = |p: P| {
        let v = sub(p, center);
        near(norm(v), r, 1e-8);
        near(dot(v, normal) / norm(normal), 0., 1e-8);
    };
    for i in 0..=100 {
        check(g.point(i as f64 / 100.).unwrap());
    }
    for &p in &c.points {
        check(p);
    }
    assert!(c.points.len() >= 2);
    point_near(c.points[0], g.point(0.).unwrap());
    if closed {
        point_near(g.point(0.).unwrap(), g.point(1.).unwrap());
        assert_ne!(
            c.points.first(),
            c.points.last(),
            "closed preview omits the seam"
        );
    } else {
        point_near(*c.points.last().unwrap(), g.point(1.).unwrap());
    }
}

fn length(c: &Curve, expected: f64) {
    near(exact(c).length_value(&|| false).unwrap(), expected, 1e-6);
}

fn xy_point(center: P, radius: f64, degrees: f64) -> P {
    let a = degrees.to_radians();
    [
        center[0] + radius * a.cos(),
        center[1] + radius * a.sin(),
        center[2],
    ]
}

#[test]
fn cnr_translated_oblique_and_reversed_normal() {
    for n in [[0., 0., 1.], [2., 2., 1.], [-2., -2., -1.], [1., 0., 0.]] {
        let low = cnr(CENTER, n, 5., 4.).unwrap();
        let high = cnr(CENTER, n, 5., 64.).unwrap();
        locus(&low, CENTER, n, 5., true);
        locus(&high, CENTER, n, 5., true);
        assert_eq!(exact(&low), exact(&high));
        assert!(low.points.len() < high.points.len());
        length(&low, 5. * TAU);
    }
}

#[test]
fn three_point_circle_and_arc_in_vertical_plane() {
    let circle = three(K::CurveCircleThree, A, B, C).unwrap();
    locus(&circle, CENTER, [1., 0., 0.], 5., true);
    for (t, p) in [(0., A), (0.25, B), (0.5, C), (0.75, D)] {
        point_near(exact(&circle).point(t).unwrap(), p);
    }
    length(&circle, 5. * TAU);

    let minor = three(K::CurveArcThree, A, B, C).unwrap();
    locus(&minor, CENTER, [1., 0., 0.], 5., false);
    for (t, p) in [(0., A), (0.5, B), (1., C)] {
        point_near(exact(&minor).point(t).unwrap(), p);
    }
    length(&minor, 5. * PI);

    // D lies on the 270-degree arc A -> B (not the 90-degree short arc).
    for (a, middle, end) in [(A, D, B), (B, D, A)] {
        let major = three(K::CurveArcThree, a, middle, end).unwrap();
        locus(&major, CENTER, [1., 0., 0.], 5., false);
        point_near(exact(&major).point(0.).unwrap(), a);
        point_near(exact(&major).point(1.).unwrap(), end);
        // The interior point must be visited in order, regardless of the
        // number of rational spans (rounding may change the span count).
        let g = exact(&major);
        let t0 = (a[2] - CENTER[2]).atan2(a[1] - CENTER[1]);
        let tangent = g.tangent(0.).unwrap();
        let sign = ((a[1] - CENTER[1]) * tangent[2] - (a[2] - CENTER[2]) * tangent[1]).signum();
        let angle = |p: P| {
            let theta = (p[2] - CENTER[2]).atan2(p[1] - CENTER[1]);
            ((theta - t0) * sign).rem_euclid(TAU)
        };
        let wanted = angle(middle);
        assert!(wanted > 0. && wanted < angle(end));
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..48 {
            let mid = (lo + hi) / 2.;
            if angle(g.point(mid).unwrap()) < wanted {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        point_near(g.point((lo + hi) / 2.).unwrap(), middle);
        length(&major, 7.5 * PI);
    }
}

#[test]
fn xy_exact_arc_degrees_start_sweep_and_full_turn() {
    for (start, sweep) in [
        (30., 120.),
        (90., -90.),
        (350., 35.),
        (-30., -270.),
        (30., 360.),
        (30., -360.),
    ] {
        let arc = xy(3., start, sweep, 24.).unwrap();
        let closed = f64::abs(sweep) == 360.;
        locus(&arc, CENTER, [0., 0., 1.], 3., closed);
        for t in [0., 0.5, 1.] {
            point_near(
                exact(&arc).point(t).unwrap(),
                xy_point(CENTER, 3., start + sweep * t),
            );
        }
        length(&arc, 3. * f64::abs(sweep).to_radians());
    }
}

#[test]
fn sed_arc_passes_endpoints_and_has_directed_start_tangent() {
    for (direction, sweep) in [([0., 0., 3.], PI / 2.), ([0., 0., -3.], 3. * PI / 2.)] {
        let arc = sed(A, B, direction).unwrap();
        locus(&arc, CENTER, [1., 0., 0.], 5., false);
        point_near(exact(&arc).point(0.).unwrap(), A);
        point_near(exact(&arc).point(1.).unwrap(), B);
        let tangent = exact(&arc).tangent(0.).unwrap();
        near(dot(tangent, direction) / norm(direction), 1., 1e-8);
        length(&arc, 5. * sweep);
    }
}

#[test]
fn legacy_arc_is_sampled_start_to_end_not_start_plus_sweep() {
    for (start, end) in [(30., 120.), (120., 30.), (350., 390.)] {
        let arc = legacy(3., start, end, 8.).unwrap();
        assert!(arc.geometry.is_none(), "legacy polyline contract");
        assert!(!arc.closed);
        assert_eq!(arc.points.len(), 9);
        for (i, &p) in arc.points.iter().enumerate() {
            let theta = start + (end - start) * i as f64 / 8.;
            point_near(p, xy_point([0.; 3], 3., theta));
        }
    }
}

#[test]
fn original_circle_graph_preserves_angular_preview_and_exact_geometry() {
    let mut graph = Graph::default();
    let id = graph.add(K::Circle, [0.; 2]).unwrap();
    graph
        .node_mut(id)
        .unwrap()
        .params
        .extend([("radius".into(), 5.), ("segments".into(), 8.)]);
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let tree = result.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    let Value::Curve(c) = &tree.branches.values().next().unwrap()[0] else {
        panic!("expected original circle");
    };
    locus(c, [0.; 3], [0., 0., 1.], 5., true);
    assert_eq!(c.points.len(), 8);
    for (i, &p) in c.points.iter().enumerate() {
        point_near(p, xy_point([0.; 3], 5., 45. * i as f64));
    }
    length(c, 5. * TAU);
}

#[test]
fn rejects_degenerate_and_nonfinite_inputs_without_panicking() {
    for r in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(cnr(CENTER, [0., 0., 1.], r, 24.).is_err());
        assert!(xy(r, 0., 90., 24.).is_err());
        assert!(legacy(r, 0., 90., 24.).is_err());
    }
    for normal in [[0.; 3], [f64::NAN, 0., 1.], [f64::INFINITY, 0., 0.]] {
        assert!(cnr(CENTER, normal, 5., 24.).is_err());
    }
    assert!(cnr([f64::NAN, 0., 0.], [0., 0., 1.], 5., 24.).is_err());
    for sweep in [0., 361., -361., f64::NAN, f64::INFINITY] {
        assert!(xy(5., 0., sweep, 24.).is_err());
    }
    assert!(xy(5., f64::NAN, 90., 24.).is_err());
    assert!(legacy(5., 90., 90., 24.).is_err());
    for (a, b, c) in [
        (A, A, C),
        (A, B, A),
        ([0., 0., 0.], [1., 0., 0.], [2., 0., 0.]),
        ([0., 0., 0.], [1., 0., 0.], [2., 1e-14, 0.]),
        (A, B, [f64::NAN, 0., 0.]),
    ] {
        for k in [K::CurveCircleThree, K::CurveArcThree] {
            assert!(three(k, a, b, c).is_err(), "{k:?}: {a:?}, {b:?}, {c:?}");
        }
    }
    for (a, b, tangent) in [(A, A, [0., 0., 1.]), (A, B, [0.; 3]), (A, B, sub(B, A))] {
        assert!(sed(a, b, tangent).is_err());
    }
}
