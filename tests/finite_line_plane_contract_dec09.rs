//! Analytic contract of the existing finite CurveLinePlane node, not the
//! infinite, multi-output PLX adapter proposed in #1625.
//! #841 owns the shallow-crossing numerical fix. The ignored regression
//! below documents a known failure of main; run it explicitly after that fix.
use nodes::curve_nodes::run_item;
use nodes::model::{NodeKind, Value};

type P = [f64; 3];
const O: P = [0.; 3];
const Z: P = [0., 0., 1.];
const TOL: f64 = 1e-9;

fn sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: P, b: P) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(a: P) -> f64 {
    dot(a, a).sqrt()
}

fn intersect(a: P, b: P, origin: P, normal: P, tol: f64) -> Result<Vec<Value>, String> {
    let a = Value::Point(a);
    let b = Value::Point(b);
    let line = run_item(NodeKind::CurveLine, &[&a, &b], &|| false)?;
    let origin = Value::Point(origin);
    let normal = Value::Point(normal);
    let tol = Value::Number(tol);
    run_item(
        NodeKind::CurveLinePlane,
        &[&line[0], &origin, &normal, &tol],
        &|| false,
    )
}

// Check an independently constructed exact point and normalized segment
// parameter, plus both geometric residuals. The node returns a point only;
// t is reconstructed, not claimed to be a public output port.
fn assert_hit(a: P, b: P, origin: P, normal: P, tol: f64, expected: (P, f64)) {
    let hits = intersect(a, b, origin, normal, tol).unwrap();
    let [Value::Point(p)] = hits.as_slice() else {
        panic!("expected exactly one point, got {} outputs", hits.len());
    };
    let delta = sub(b, a);
    let t = dot(sub(*p, a), delta) / dot(delta, delta);
    let reconstructed = std::array::from_fn(|i| a[i] + t * delta[i]);
    assert!(p.iter().all(|v| v.is_finite()));
    assert!(norm(sub(*p, expected.0)) <= 1e-12);
    assert!((0. ..=1.).contains(&t), "outside finite segment: {t}");
    assert!((t - expected.1).abs() <= 1e-12);
    assert!(norm(sub(*p, reconstructed)) <= 1e-12);
    let residual = dot(normal, sub(*p, origin)).abs() / norm(normal);
    assert!(
        residual <= tol,
        "plane residual: {residual}, tolerance: {tol}"
    );
}

#[test]
fn oblique_translated_plane_residual_and_reversed_segment_parameter() {
    // Plane 3(x-10)+4(y-20)=0. Exact hit (14,17,33).
    // Endpoints = hit - (2,1,4), hit + 3*(2,1,4).
    let origin = [10., 20., 30.];
    let a = [12., 16., 29.];
    let b = [20., 20., 45.];
    let p = [14., 17., 33.];
    // Normal sign and scale must not change the world point.
    for normal in [[3., 4., 0.], [-6., -8., 0.], [30., 40., 0.]] {
        assert_hit(a, b, origin, normal, TOL, (p, 0.25));
        assert_hit(b, a, origin, normal, TOL, (p, 0.75));
    }
}

#[test]
fn endpoint_and_exterior_parameter_contract() {
    let a = [3., -7., -2.];
    let b = [3., -7., 6.];
    let p = [3., -7., 0.];
    assert_hit(a, b, O, Z, TOL, (p, 0.25));
    assert_hit(p, b, O, Z, TOL, (p, 0.));
    assert_hit(a, p, O, Z, TOL, (p, 1.));
    // Infinite-line roots at t=-2 and t=3 are not finite segment hits.
    for (a, b) in [
        ([3., -7., 2.], [3., -7., 3.]),
        ([3., -7., -3.], [3., -7., -2.]),
    ] {
        assert!(intersect(a, b, O, Z, TOL).unwrap().is_empty());
    }
    // A root just outside the segment is clamped to the endpoint if it
    // is within the existing distance tolerance, not extrapolated.
    let near = [0., 0., TOL * 0.1];
    assert_hit(near, [0., 0., 2.], O, Z, TOL, (near, 0.));
    assert!(
        intersect([0., 0., TOL * 2.], [0., 0., 2.], O, Z, TOL)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn parallel_empty_coplanar_error_and_invalid_normal() {
    for z in [2., -2.] {
        assert!(
            intersect([0., 0., z], [5., 0., z], O, Z, TOL)
                .unwrap()
                .is_empty()
        );
    }
    // No unique point: not an empty successful result.
    let error = intersect(O, [5., 0., 0.], O, Z, TOL).unwrap_err();
    assert!(error.contains("重複"), "{error}");
    assert!(intersect([0., 0., -1.], Z, O, O, TOL).is_err());
}

#[test]
fn asymmetric_shallow_crossing_above_current_cutoff() {
    let h = 2.0_f64.powi(-36);
    // z=-h+4ht; exact t=1/4, x=1/2. Angle is about 2h radians.
    assert_hit(
        [0., 0., -h],
        [2., 0., 3. * h],
        O,
        Z,
        h / 2.,
        ([0.5, 0., 0.], 0.25),
    );
}

#[test]
#[ignore = "known main defect: fixed angular cutoff; numerical fix owned by #841"]
fn shallow_crossing_below_cutoff_must_not_be_parallel_or_overlap() {
    let h = 2.0_f64.powi(-48);
    // Same exact root as above; angle ~7.1e-15 rad. Current main
    // returns Ok(empty) at h/2 and Err(overlap) at 2h. Neither is correct.
    // The tolerance below the GUI minimum intentionally probes the direct
    // node API. The default-tolerance case also exercises the defect.
    for tol in [h / 2., 2. * h, 1e-6] {
        assert_hit(
            [0., 0., -h],
            [2., 0., 3. * h],
            O,
            Z,
            tol,
            ([0.5, 0., 0.], 0.25),
        );
    }
}
