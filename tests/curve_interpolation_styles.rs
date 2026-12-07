//! Independent interpolation sites with exact, unequal 3D chord lengths 1, 4, 9, 16.
use nodes::curve_geometry::{InterpolationParameterization as Style, NurbsCurve, Point3};
use nodes::curve_nodes;
use nodes::model::{Graph, NodeKind, Value};

const POINTS: [Point3; 5] = [
    [0., 0., 0.],
    [1., 0., 0.],
    [1., 4., 0.],
    [1., 4., 9.],
    [17., 4., 9.],
];
const CASES: [(Style, [f64; 5]); 3] = [
    (Style::Uniform, [0., 0.25, 0.5, 0.75, 1.]),
    (
        Style::ChordLength,
        [0., 1. / 30., 5. / 30., 14. / 30., 1.],
    ),
    (Style::Centripetal, [0., 0.1, 0.3, 0.6, 1.]),
];

fn near(actual: Point3, expected: Point3) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-9, "{actual:?} != {expected:?}");
    }
}

#[test]
fn all_styles_hit_interpolation_sites_not_control_points() {
    let curves = CASES.map(|(style, parameters)| {
        let curve =
            NurbsCurve::interpolate_with_parameterization(&POINTS, 3, style, &|| false).unwrap();
        assert_eq!(curve.degree(), 3);
        assert_eq!(curve.domain(), [0., 1.]);
        assert!(!curve.periodic());
        assert_eq!(curve.control_points().len(), POINTS.len());
        assert_ne!(curve.control_points().as_slice(), POINTS.as_slice());
        // Five controls, cubic: only one interior knot, the mean of the three interior sites.
        let expected_knot = (parameters[1] + parameters[2] + parameters[3]) / 3.;
        assert!((curve.knots()[4] - expected_knot).abs() < 1e-12);
        for (t, point) in parameters.into_iter().zip(POINTS) {
            near(curve.point(t).unwrap(), point);
        }
        curve
    });
    // A style selector must change the geometry for this nonuniform fixture.
    assert_ne!(curves[0].control_points(), curves[1].control_points());
    assert_ne!(curves[1].control_points(), curves[2].control_points());
    assert_eq!(
        curves[1],
        NurbsCurve::interpolate(&POINTS, 3, &|| false).unwrap()
    );
}

#[test]
fn reversed_input_hits_reversed_sites_and_equal_chords_agree() {
    let mut reversed = POINTS;
    reversed.reverse();
    for (style, parameters) in CASES {
        let curve =
            NurbsCurve::interpolate_with_parameterization(&reversed, 3, style, &|| false).unwrap();
        for (t, point) in parameters.into_iter().zip(POINTS) {
            near(curve.point(1. - t).unwrap(), point);
        }
    }
    let equal = [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]];
    let curves = CASES.map(|(style, _)| {
        NurbsCurve::interpolate_with_parameterization(&equal, 3, style, &|| false).unwrap()
    });
    assert_eq!(curves[0], curves[1]);
    assert_eq!(curves[1], curves[2]);
}

#[test]
fn kernel_boundaries_and_cancellation() {
    let repeated = [[0.; 3], [0.; 3]];
    let invalid = [[0.; 3], [f64::NAN, 1., 0.]];
    for (style, _) in CASES {
        let line = NurbsCurve::interpolate_with_parameterization(&POINTS[..2], 1, style, &|| false)
            .unwrap();
        near(line.point(0.5).unwrap(), [0.5, 0., 0.]);
        for points in [&POINTS[..1], &repeated[..], &invalid[..]] {
            assert!(
                NurbsCurve::interpolate_with_parameterization(points, 1, style, &|| false)
                    .is_err()
            );
        }
        for degree in [0, 5, 13] {
            assert!(
                NurbsCurve::interpolate_with_parameterization(&POINTS, degree, style, &|| false)
                    .is_err()
            );
        }
        assert!(
            NurbsCurve::interpolate_with_parameterization(&POINTS, 3, style, &|| true).is_err()
        );
    }
}

#[test]
fn node_modes_use_native_geometry_and_preserve_legacy_inputs() {
    let kind = NodeKind::CurveInterpolate;
    let specs = kind.spec().inputs;
    assert_eq!(
        specs.iter().map(|s| s.key).collect::<Vec<_>>(),
        ["points", "degree", "segments", "knot_style"]
    );
    assert_eq!(specs[3].default, Some(1.));
    assert!(specs[3].integer);
    let mut graph = Graph::default();
    let id = graph.add(kind, [0.; 2]).unwrap();
    assert_eq!(graph.node(id).unwrap().params["knot_style"], 1.);

    let points = POINTS.map(Value::Point);
    let degree = [Value::Number(3.)];
    let segments = [Value::Number(8.)];
    let legacy = curve_nodes::run_list(kind, &[&points, &degree, &segments], &|| false).unwrap();
    for (index, (_, parameters)) in CASES.into_iter().enumerate() {
        let style = [Value::Number(index as f64)];
        let out = curve_nodes::run_list(
            kind,
            &[&points, &degree, &segments, &style],
            &|| false,
        )
        .unwrap();
        assert_eq!(out.len(), 1);
        if index == 1 {
            assert_eq!(out, legacy);
        }
        let Value::Curve(curve) = &out[0] else {
            panic!("expected a curve");
        };
        let native = curve.geometry.as_ref().expect("native curve geometry");
        for (t, point) in parameters.into_iter().zip(POINTS) {
            near(native.point(t).unwrap(), point);
        }
    }
    for invalid in [-1., 0.5, 3., f64::NAN, f64::INFINITY] {
        let style = [Value::Number(invalid)];
        assert!(
            curve_nodes::run_list(kind, &[&points, &degree, &segments, &style], &|| false)
                .is_err()
        );
    }
}
