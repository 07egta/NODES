//! Plane/plane line contract for the existing split Point and Direction nodes.
//! Public reference: https://grasshopperdocs.com/components/grasshopperintersect/planePlane.html
//! Parallel/coincident policy: RhinoCommon Intersection.PlanePlane.
//! Analytic fixtures, not a Grasshopper runtime recording.

use nodes::math_nodes;
use nodes::model::{NodeKind, Value};

type Vec3 = [f64; 3];

fn output(kind: NodeKind, input: &[Vec3]) -> Result<Vec3, String> {
    let values: Vec<_> = input.iter().copied().map(Value::Point).collect();
    let args: Vec<_> = values.iter().collect();
    match math_nodes::run_item(kind, &args, &|| false)?.as_slice() {
        [Value::Point(p)] => Ok(*p),
        other => panic!("expected one Point, got {other:?}"),
    }
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(v: Vec3) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn normalized(v: Vec3) -> Vec3 {
    let length = norm(v);
    v.map(|x| x / length)
}

fn assert_line(p: Vec3, n: Vec3, q: Vec3, m: Vec3, expected: Vec3, tangent: Vec3) {
    let origin = output(NodeKind::PlaneIntersectionPoint, &[p, n, q, m]).unwrap();
    let direction = output(NodeKind::PlaneIntersectionDirection, &[n, m]).unwrap();
    assert!(origin.iter().chain(&direction).all(|x| x.is_finite()));
    assert!(
        norm(sub(origin, expected)) <= 1e-9,
        "nearest point: {origin:?} != {expected:?}"
    );
    assert!((norm(direction) - 1.0).abs() <= 1e-12);
    assert!(
        norm(sub(direction, normalized(tangent))) <= 1e-12,
        "direction {direction:?} != normalized {tangent:?}"
    );
    assert!(dot(origin, direction).abs() <= 1e-9);

    // Check signed distances on both planes, including points away from the
    // origin of the returned line. A single point residual cannot establish
    // that the direction is correct (especially at shallow crossing angles).
    for (plane_origin, normal) in [(p, n), (q, m)] {
        let normal = normalized(normal);
        assert!(dot(normal, direction).abs() <= 1e-12);
        for t in [-100.0, -1.0, 0.0, 1.0, 100.0] {
            let sample = std::array::from_fn(|i| direction[i].mul_add(t, origin[i]));
            let residual = dot(normal, sub(sample, plane_origin));
            assert!(
                residual.abs() <= 1e-9,
                "t={t}, point={sample:?}, signed distance={residual:e}"
            );
        }
    }
}

fn assert_no_line(p: Vec3, n: Vec3, q: Vec3, m: Vec3) {
    let point = output(NodeKind::PlaneIntersectionPoint, &[p, n, q, m]).unwrap_err();
    let direction = output(NodeKind::PlaneIntersectionDirection, &[n, m]).unwrap_err();
    assert!(point.contains("平行"), "{point}");
    assert!(direction.contains("平行"), "{direction}");
}

#[test]
fn orthogonal_offset_planes_give_the_same_line_in_both_orders() {
    let p = [3.0, 7.0, -2.0];
    let q = [9.0, -4.0, 5.0];
    let n = [2.0, 0.0, 0.0];
    let m = [0.0, 5.0, 0.0];
    let expected = [3.0, -4.0, 0.0];
    assert_line(p, n, q, m, expected, [0.0, 0.0, 1.0]);
    assert_line(q, m, p, n, expected, [0.0, 0.0, -1.0]);
}

#[test]
fn oblique_planes_preserve_line_under_normal_scaling_and_reversal() {
    // x + 2y = 9 and y + 2z = 12; closest point (1,4,4).
    // The independent tangent (4,-2,1) solves both homogeneous equations.
    let p = [7.0, 1.0, 4.0];
    let q = [1.0, 8.0, 2.0];
    let n = [1.0, 2.0, 0.0];
    let m = [0.0, 1.0, 2.0];
    let expected = [1.0, 4.0, 4.0];
    let d = [4.0, -2.0, 1.0];
    for (sa, sb) in [(1.0_f64, 1.0_f64), (8.0, 0.25), (-2.0, 16.0), (1e-100, 1e6)] {
        let a = n.map(|x| x * sa);
        let b = m.map(|x| x * sb);
        let tangent = d.map(|x| x * sa.signum() * sb.signum());
        assert_line(p, a, q, b, expected, tangent);
        assert_line(q, b, p, a, expected, tangent.map(|x| -x));
    }
}

#[test]
fn parallel_and_coincident_planes_have_no_unique_line() {
    let p = [2.0, 3.0, 4.0];
    let n = [1.0, 2.0, 0.0];
    for m in [[2.0, 4.0, 0.0], [-3.0, -6.0, 0.0]] {
        assert_no_line(p, n, [3.0, 3.0, 4.0], m);
        // Shift within the same plane rather than using identical origins.
        assert_no_line(p, n, [6.0, 1.0, -5.0], m);
    }
}

#[test]
fn shallow_non_axis_aligned_normals_keep_both_outputs_consistent() {
    // x+2y+3z=14, (1+s)x+2y+3z=14+s => x=1.
    // Closest point is (1,2,3), tangent (0,3,-2), independently of s.
    let p = [3.0, 1.0, 3.0];
    let q = [1.0, 5.0, 1.0];
    let n = [1.0, 2.0, 3.0];
    let expected = [1.0, 2.0, 3.0];
    let d = [0.0, 3.0, -2.0];
    for exponent in [-20, -30, -36, -37] {
        let m = [1.0 + 2_f64.powi(exponent), 2.0, 3.0];
        assert_line(p, n, q, m, expected, d);
        assert_line(q, m, p, n, expected, d.map(|x| -x));
    }
}

#[test]
fn existing_angular_cutoff_applies_to_point_and_direction() {
    // For these axis-aligned normals sin(theta) = |s|/sqrt(1+s*s).
    let p = [6.0, -7.0, 2.0];
    let q = [-3.0, 9.0, 2.0];
    let n = [0.0, 0.0, 1.0];
    for s in [2_f64.powi(-30), 2_f64.powi(-39)] {
        let m = [s, 0.0, 1.0];
        assert_line(p, n, q, m, [-3.0, 0.0, 2.0], [0.0, 1.0, 0.0]);
    }
    for s in [0.0, 2_f64.powi(-40), 2_f64.powi(-45)] {
        assert_no_line(p, n, q, [s, 0.0, 1.0]);
    }
}

#[test]
fn invalid_normals_and_out_of_range_points_are_not_fabricated() {
    let p = [0.0; 3];
    let n = [0.0, 0.0, 1.0];
    for m in [[0.0; 3], [f64::NAN, 0.0, 1.0], [f64::INFINITY, 0.0, 1.0]] {
        assert!(output(NodeKind::PlaneIntersectionPoint, &[p, n, p, m]).is_err());
        assert!(output(NodeKind::PlaneIntersectionDirection, &[n, m]).is_err());
        assert!(output(NodeKind::PlaneIntersectionDirection, &[m, n]).is_err());
    }
    // Valid angle, but x=2^40 lies outside the existing 1e9 Point domain.
    let m = [2_f64.powi(-38), 0.0, 1.0];
    let q = [0.0, 0.0, 4.0];
    assert!(output(NodeKind::PlaneIntersectionPoint, &[p, n, q, m]).is_err());
    assert!(output(NodeKind::PlaneIntersectionDirection, &[n, m]).is_ok());
}
