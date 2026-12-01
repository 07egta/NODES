//! Positive curvature on a genuine trimmed B-spline face must not flip at interior UVs.
use solidcraft_geom::Vec3;
use solidcraft_kernel::frames_across;
use truck_modeling as mt;

fn z(x: f64) -> f64 {
    x * x + 0.125 * x * x * x
}
fn dz(x: f64) -> f64 {
    2.0 * x + 0.375 * x * x
}

fn controls(a: f64, b: f64, y: f64) -> Vec<mt::Point3> {
    let t = (b - a) / 3.0;
    vec![
        mt::Point3::new(a, y, z(a)),
        mt::Point3::new(a + t, y, z(a) + t * dz(a)),
        mt::Point3::new(b - t, y, z(b) - t * dz(b)),
        mt::Point3::new(b, y, z(b)),
    ]
}

fn cubic(y: f64) -> mt::Curve {
    mt::Curve::BSplineCurve(mt::BSplineCurve::new(mt::KnotVec::bezier_knot(3), controls(0.0, 1.0, y)))
}

fn make_face(a: f64) -> mt::Face {
    let p0 = mt::Point3::new(0.0, 0.0, z(0.0));
    let p1 = mt::Point3::new(1.0, 0.0, z(1.0));
    let p2 = mt::Point3::new(1.0, 2.0, z(1.0));
    let p3 = mt::Point3::new(0.0, 2.0, z(0.0));
    let [v0, v1, v2, v3] = [p0, p1, p2, p3].map(mt::Vertex::new);
    let line = |a, b| mt::Curve::Line(mt::Line(a, b));
    let wire: mt::Wire = vec![
        mt::Edge::try_new(&v0, &v1, cubic(0.0)).unwrap(),
        mt::Edge::try_new(&v1, &v2, line(p1, p2)).unwrap(),
        mt::Edge::try_new(&v3, &v2, cubic(2.0)).unwrap().inverse(),
        mt::Edge::try_new(&v3, &v0, line(p3, p0)).unwrap(),
    ]
    .into();
    let rows = controls(a, 1.0, 0.0).into_iter().zip(controls(a, 1.0, 2.0)).map(|(p, q)| vec![p, q]).collect();
    let surf = mt::BSplineSurface::new((mt::KnotVec::bezier_knot(3), mt::KnotVec::bezier_knot(1)), rows);
    mt::Face::try_new(vec![wire], mt::Surface::BSplineSurface(surf)).unwrap()
}

fn check(a: f64) {
    let face = make_face(a);
    // Actual trimmed edge at x=0, oriented down in y; leaves the face in −x.
    let p = Vec3::new(0.0, 1.0, 0.0);
    let (f, _) = frames_across(&face, &[(p, -Vec3::Y)], 2.0, true).unwrap()[0];
    assert_eq!(f.p, p);
    assert!(f.leave.dist(-Vec3::X) < 1e-9, "{f:?}");
    assert!(f.bend.dist(Vec3::new(0.0, 0.0, 2.0)) < 1e-7, "curvature: {f:?}");
    assert!(f.bend_change.dist(Vec3::new(4.0, 0.0, -0.75)) < 1e-5, "curvature change towards −x: {f:?}");
}

#[test]
fn central_stencil_on_a_trimmed_edge_has_the_analytic_bend() {
    check(-1.0);
}

#[test]
fn one_sided_control_at_natural_edge_has_the_analytic_bend() {
    check(0.0);
}
