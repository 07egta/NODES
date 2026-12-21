use nodes::curve_geometry::{CurveGeometry, KnotSide, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind, Value};
use std::sync::Arc;

type P = [f64; 3];

fn poly(points: &[P], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn round(input: &Value, radius: f64, steps: f64) -> Result<Arc<Curve>, String> {
    let out = run_item(
        NodeKind::PolylineFillet,
        &[input, &Value::Number(radius), &Value::Number(steps)],
        &|| false,
    )?;
    let Value::Curve(c) = &out[0] else {
        panic!("expected curve");
    };
    Ok(c.clone())
}

fn distance(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn near(a: P, b: P, tolerance: f64) {
    assert!(distance(a, b) <= tolerance, "{a:?} != {b:?}");
}

fn direction(p: P) -> P {
    let n = p[0].hypot(p[1]).hypot(p[2]);
    assert!(n > 0.);
    p.map(|v| v / n)
}

fn tangent(g: &CurveGeometry, t: f64, side: KnotSide) -> P {
    direction(g.derivative_jet(t, 1, side).unwrap()[1])
}

fn assert_g1(g: &CurveGeometry, tol: f64) {
    let breaks = g.breaks();
    for &t in &breaks[1..breaks.len() - 1] {
        near(
            tangent(g, t, KnotSide::Left),
            tangent(g, t, KnotSide::Right),
            tol,
        );
    }
}

#[test]
fn exact_right_angle_radius_contacts_and_g1_do_not_depend_on_preview() {
    let input = poly(&[[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]], false);
    let coarse = round(&input, 2., 1.).unwrap();
    let fine = round(&input, 2., 16.).unwrap();
    let g = coarse.geometry.as_ref().unwrap();
    assert_eq!(coarse.geometry, fine.geometry);
    assert_eq!(coarse.points.len(), 4);
    assert_eq!(fine.points.len(), 19);
    assert_eq!(g.as_nurbs().unwrap().degree(), 2);
    let breaks = g.breaks();
    assert_eq!(breaks.len(), 4);
    near(g.point(breaks[1]).unwrap(), [8., 0., 0.], 1e-12);
    near(g.point(breaks[2]).unwrap(), [10., 2., 0.], 1e-12);
    assert_g1(g, 1e-10);
    near(tangent(g, breaks[1], KnotSide::Right), [1., 0., 0.], 1e-10);
    near(tangent(g, breaks[2], KnotSide::Left), [0., 1., 0.], 1e-10);
    for j in 0..=64 {
        let t = breaks[1] + (breaks[2] - breaks[1]) * j as f64 / 64.;
        let p = g.point(t).unwrap();
        assert!((distance(p, [8., 2., 0.]) - 2.).abs() < 1e-10);
    }
}

#[test]
fn oblique_corners_in_xz_plane_and_reversed_direction() {
    for turn in [std::f64::consts::PI / 3., 2. * std::f64::consts::PI / 3.] {
        let (s, c) = turn.sin_cos();
        let v = [[0., 0., 0.], [10., 0., 0.], [10. + 10. * c, 0., 10. * s]];
        let result = round(&poly(&v, false), 1., 12.).unwrap();
        let g = result.geometry.as_ref().unwrap();
        let d = (turn / 2.).tan();
        let center = [10. - d, 0., 1.];
        let b = g.breaks();
        near(g.point(b[1]).unwrap(), [10. - d, 0., 0.], 1e-10);
        near(g.point(b[2]).unwrap(), [10. + d * c, 0., d * s], 1e-10);
        assert_g1(g, 1e-10);
        for j in 0..=32 {
            let t = b[1] + (b[2] - b[1]) * j as f64 / 32.;
            assert!((distance(g.point(t).unwrap(), center) - 1.).abs() < 1e-10);
        }
        let mut reversed = v;
        reversed.reverse();
        let reverse = round(&poly(&reversed, false), 1., 12.).unwrap();
        let rg = reverse.geometry.as_ref().unwrap();
        for j in 0..=100 {
            let t = j as f64 / 100.;
            near(g.point(t).unwrap(), rg.point(1. - t).unwrap(), 1e-10);
        }
    }
}

#[test]
fn closed_short_edges_meet_at_midpoints_without_zero_length_lines() {
    let side = 2e-6;
    let input = poly(
        &[
            [0., 0., 0.],
            [side, 0., 0.],
            [side, side, 0.],
            [0., side, 0.],
        ],
        true,
    );
    let result = round(&input, 10., 8.).unwrap();
    let g = result.geometry.as_ref().unwrap();
    assert!(result.closed && g.closed().unwrap());
    assert_eq!(g.breaks().len(), 5);
    assert_eq!(result.points.len(), 32);
    assert_g1(g, 1e-9);
    near(
        tangent(g, 0., KnotSide::Right),
        tangent(g, 1., KnotSide::Left),
        1e-9,
    );
    for j in 0..=100 {
        let p = g.point(j as f64 / 100.).unwrap();
        assert!((distance(p, [side / 2., side / 2., 0.]) - side / 2.).abs() < 1e-13);
    }
}

#[test]
fn exact_degree_one_input_uses_active_knots_and_not_stale_preview() {
    let points = [[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]];
    let original = CurveGeometry::nurbs(NurbsCurve::polyline(points.to_vec(), false).unwrap());
    let input = Value::Curve(Arc::new(Curve {
        points: vec![[50., 50., 50.], [60., 60., 60.]],
        closed: false,
        geometry: Some(original.reversed()),
    }));
    let expected = round(&poly(&[points[2], points[1], points[0]], false), 2., 8.).unwrap();
    let actual = round(&input, 2., 8.).unwrap();
    assert_eq!(actual.geometry, expected.geometry);
    assert_eq!(actual.points, expected.points);
}

#[test]
fn invalid_radius_steps_cusps_and_non_polyline_fail_explicitly() {
    let input = poly(&[[0., 0., 0.], [10., 0., 0.], [10., 10., 0.]], false);
    for (r, s) in [(-1., 8.), (f64::NAN, 8.), (2., 0.), (2., 65.), (2., 1.5)] {
        assert!(round(&input, r, s).is_err());
    }
    assert!(round(&input, 1e-15, 8.).is_err());
    let cusp = poly(&[[0., 0., 0.], [10., 0., 0.], [1., 0., 0.]], false);
    let duplicate = poly(&[[0., 0., 0.], [0., 0., 0.], [1., 0., 0.]], false);
    assert!(round(&cusp, 1., 8.).is_err());
    assert!(round(&duplicate, 1., 8.).is_err());
    let arc = CurveGeometry::arc(
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        0.,
        std::f64::consts::FRAC_PI_2,
    )
    .unwrap();
    let curved = Value::Curve(Arc::new(Curve {
        points: arc.preview(8, &|| false).unwrap(),
        closed: false,
        geometry: Some(arc),
    }));
    assert!(round(&curved, 1., 8.).is_err());
    // The node has one curve input, not two independently positioned curves.
    let disjoint = poly(&[[50., 0., 0.], [60., 0., 0.]], false);
    assert!(
        run_item(
            NodeKind::PolylineFillet,
            &[&input, &disjoint, &Value::Number(8.)],
            &|| false
        )
        .is_err()
    );
}

#[test]
fn zero_radius_and_straight_path_keep_input_identity() {
    let line = poly(&[[0., 0., 0.], [5., 0., 0.], [10., 0., 0.]], false);
    let Value::Curve(original) = &line else {
        panic!("expected curve");
    };
    assert!(Arc::ptr_eq(original, &round(&line, 1., 8.).unwrap()));
    assert!(Arc::ptr_eq(original, &round(&line, 0., 8.).unwrap()));
}
