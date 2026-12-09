use nodes::math_nodes;
use nodes::model::{NodeKind, Value};

fn crossing(p: [f64; 3], n: [f64; 3], q: [f64; 3], m: [f64; 3]) -> Result<[f64; 3], String> {
    let args = [p, n, q, m].map(Value::Point);
    let result = math_nodes::run_item(
        NodeKind::PlaneIntersectionPoint,
        &[&args[0], &args[1], &args[2], &args[3]],
        &|| false,
    )?;
    match result.as_slice() {
        [Value::Point(point)] => Ok(*point),
        _ => panic!("expected a point: {result:?}"),
    }
}

#[test]
fn shallow_plane_crossing_retains_its_offset_at_different_model_origins() {
    for x in [0., 99_990., -99_990., 2_f64.powi(28)] {
        for slope in [
            2_f64.powi(-14),
            2_f64.powi(-22),
            2_f64.powi(-30),
            2_f64.powi(-38),
        ] {
            let p = [x, 0., 7.];
            let q = [x, 1., -9.];
            let n = [1., 0., 0.];
            let m = [1., slope, 0.];
            for out in [
                crossing(p, n, q, m).unwrap(),
                crossing(q, m, p, n).unwrap(),
                crossing(p, [-1., 0., 0.], q, m).unwrap(),
            ] {
                let [px, py, pz] = out;
                let residual_a = px - x;
                let residual_b = slope.mul_add(py - 1., residual_a);
                assert!(
                    residual_a.abs() <= 1e-8 && (residual_b / slope).abs() <= 1e-8,
                    "x={x}, slope={slope}: {out:?}, plane residuals {residual_a:e}, {residual_b:e}"
                );
                assert!(pz.abs() <= 1e-10, "origin-nearest point: {out:?}");
            }
        }
    }
}

#[test]
fn skew_axes_still_return_the_origin_nearest_point_on_the_line() {
    // x-z=3 and y-z=6 give (3+t,6+t,t), closest to the origin at t=-3.
    let n = [1., 0., -1.];
    let m = [0., 1., -1.];
    for z in [0., 1_000_000., -1_000_000.] {
        let [x, y, v] = crossing([z + 3., 7., z], n, [11., -z + 6., -z], m).unwrap();
        assert!((x - v - 3.).abs() < 1e-8);
        assert!((y - v - 6.).abs() < 1e-8);
        assert!((x + y + v).abs() < 1e-8, "tangent component not removed");
    }
}

#[test]
fn the_existing_nearly_parallel_rejection_and_finite_checks_remain() {
    let a = [1., 0., 0.];
    for b in [a, [-1., 0., 0.], [1., 2_f64.powi(-40), 0.]] {
        let error = crossing([0.; 3], a, [0., 1., 0.], b).unwrap_err();
        assert!(error.contains("平行"), "{error}");
    }
    assert!(crossing([0.; 3], [f64::NAN, 0., 0.], [0.; 3], a).is_err());
}
