//! Analytic named-lane oracles, independent of the division/closest-point kernels.
use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::curve_nodes::{grouped_curve_ports, run_grouped_curve_item, run_item};
use nodes::model::{Curve, DataType, NodeKind as K, Value};
use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

fn value(g: CurveGeometry) -> Value {
    Value::Curve(Arc::new(Curve {
        closed: g.closed().unwrap(),
        points: g.preview(16, &|| false).unwrap(),
        geometry: Some(g),
    }))
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 1e-9, "{actual} != {expected}");
}

fn point(v: &Value, expected: [f64; 3]) {
    let Value::Point(p) = v else {
        panic!("expected a point, got {v:?}");
    };
    for (&actual, expected) in p.iter().zip(expected) {
        near(actual, expected);
    }
}

fn grouped(k: K, c: &Value, v: f64) -> Vec<Vec<Value>> {
    run_grouped_curve_item(k, &[c, &Value::Number(v)], &|| false).unwrap()
}

#[test]
fn division_named_lanes_match_nonuniform_rational_line_and_reverse() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            1,
            vec![[0.; 3], [3., 4., 0.]],
            vec![1., 2.],
            vec![2., 2., 6., 6.],
        )
        .unwrap(),
    );
    for reverse in [false, true] {
        let c = value(if reverse { g.reversed() } else { g.clone() });
        for (k, input, fractions) in [
            (K::CurveDivide, 4., vec![0., 0.25, 0.5, 0.75, 1.]),
            (K::CurveDivideLength, 2., vec![0., 0.4, 0.8, 1.]),
        ] {
            let out = grouped(k, &c, input);
            let ports = grouped_curve_ports(k);
            assert_eq!(
                ports.iter().map(|p| (p.id, p.kind)).collect::<Vec<_>>(),
                vec![
                    (4, DataType::Point),
                    (5, DataType::Point),
                    (6, DataType::Number)
                ]
            );
            assert_eq!(out.len(), 3);
            assert!(out.iter().all(|lane| lane.len() == fractions.len()));
            for (i, f) in fractions.into_iter().enumerate() {
                let f = if reverse { 1. - f } else { f };
                // For homogeneous endpoint weights 1 and 2, geometric fraction
                // f = 2*s/(1+s), so native parameter u = 2 + 4*f/(2-f).
                let u = 2. + 4. * f / (2. - f);
                point(&out[0][i], [3. * f, 4. * f, 0.]);
                let sign = if reverse { -1. } else { 1. };
                point(&out[1][i], [sign * 0.6, sign * 0.8, 0.]);
                near(out[2][i].number().unwrap(), u);
            }
            let legacy = run_item(k, &[&c, &Value::Number(input)], &|| false).unwrap();
            assert_eq!(out[0], legacy);
        }
    }
}

#[test]
fn circle_seam_and_arc_native_parameter_lanes_are_aligned() {
    let g = CurveGeometry::nurbs(
        NurbsCurve::new(
            2,
            vec![[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
            vec![1., 0.5_f64.sqrt(), 1.],
            vec![2., 2., 2., 8., 8., 8.],
        )
        .unwrap(),
    );
    let out = grouped(K::CurveDivide, &value(g), 2.);
    for (i, u) in [2., 5., 8.].into_iter().enumerate() {
        let theta = i as f64 * FRAC_PI_2 / 2.;
        point(&out[0][i], [theta.cos(), theta.sin(), 0.]);
        point(&out[1][i], [-theta.sin(), theta.cos(), 0.]);
        near(out[2][i].number().unwrap(), u);
    }
    let circle = CurveGeometry::arc([0.; 3], [2., 0., 0.], [0., 2., 0.], 0., TAU).unwrap();
    for reverse in [false, true] {
        let g = if reverse {
            circle.reversed()
        } else {
            circle.clone()
        };
        let [start, end] = g.domain();
        let out = grouped(K::CurveDivide, &value(g), 4.);
        assert_eq!(out.iter().map(Vec::len).collect::<Vec<_>>(), vec![4, 4, 4]);
        #[allow(clippy::needless_range_loop)] // indexes three parallel output lists
        for i in 0..4 {
            let sign = if reverse { -1. } else { 1. };
            let theta = sign * i as f64 * FRAC_PI_2;
            point(&out[0][i], [2. * theta.cos(), 2. * theta.sin(), 0.]);
            point(&out[1][i], [-sign * theta.sin(), sign * theta.cos(), 0.]);
            near(
                out[2][i].number().unwrap(),
                start + (end - start) * i as f64 / 4.,
            );
        }
    }
}

#[test]
fn torsion_point_and_scalar_on_helix_and_reverse() {
    let g = CurveGeometry::helix(
        [0.; 3],
        [2., 0., 0.],
        [0., 2., 0.],
        [0., 0., 3. * TAU],
        1.,
        0.,
    )
    .unwrap();
    for reverse in [false, true] {
        let c = value(if reverse { g.reversed() } else { g.clone() });
        let out = grouped(K::CurveTorsion, &c, 0.25);
        assert_eq!(
            grouped_curve_ports(K::CurveTorsion)
                .iter()
                .map(|p| (p.id, p.kind))
                .collect::<Vec<_>>(),
            vec![(4, DataType::Point), (5, DataType::Number)]
        );
        let f = if reverse { 0.75 } else { 0.25 };
        let theta = f * TAU;
        point(&out[0][0], [2. * theta.cos(), 2. * theta.sin(), 3. * theta]);
        near(out[1][0].number().unwrap(), 3. / 13.);
        assert_eq!(
            out[1],
            run_item(K::CurveTorsion, &[&c, &Value::Number(0.25)], &|| false).unwrap()
        );
    }
}

#[test]
fn malformed_and_cancelled_inputs_do_not_publish_partial_lanes() {
    let g =
        CurveGeometry::nurbs(NurbsCurve::polyline(vec![[0.; 3], [10., 0., 0.]], false).unwrap());
    let c = value(g);
    for (k, invalid) in [
        (K::CurveDivide, 1.5),
        (K::CurveDivide, 513.),
        (K::CurveDivideLength, 0.),
        (K::CurveDivideLength, -1.),
        (K::CurveDivideLength, f64::NAN),
        (K::CurveTorsion, 2.),
    ] {
        assert!(run_grouped_curve_item(k, &[&c, &Value::Number(invalid)], &|| false).is_err());
    }
    assert!(run_grouped_curve_item(K::CurveDivide, &[&c], &|| false).is_err());
    assert!(run_grouped_curve_item(K::CurveDivide, &[&c, &Value::Number(2.)], &|| true).is_err());
    assert!(
        run_grouped_curve_item(K::CurveTorsion, &[&c, &Value::Number(0.5)], &|| false).is_err()
    );
}
