use nodes::gh_curve_surface::{run_item, run_list};
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

fn poly(points: &[[f64; 3]], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn item(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
    let refs: Vec<&Value> = args.iter().collect();
    run_item(kind, &refs, &|| false)
}

fn numbers(values: &[Value]) -> Vec<f64> {
    values.iter().map(|v| v.number().expect("number")).collect()
}

fn square() -> Value {
    poly(
        &[[0., 0., 0.], [10., 0., 0.], [10., 10., 0.], [0., 10., 0.]],
        true,
    )
}

#[test]
fn ids_are_snake_case_and_registered() {
    for (kind, id) in [
        (K::CurveSegmentLengths, "curve_segment_lengths"),
        (K::PointInCurve, "point_in_curve"),
        (K::CurveCatenary, "curve_catenary"),
        (K::SurfaceFromGrid, "surface_from_grid"),
        (K::ExtrudeToPoint, "extrude_to_point"),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(K::all().contains(&kind));
        assert!(!kind.spec().description.is_empty());
    }
}

#[test]
fn lengths_planarity_and_containment() {
    let lengths = numbers(&item(K::CurveSegmentLengths, &[square()]).unwrap());
    assert_eq!(lengths, vec![10.; 4]);
    let flat = item(K::CurvePlanarCheck, &[square(), Value::Number(0.01)]).unwrap();
    assert_eq!(numbers(&flat), vec![1.]);
    let bent = poly(
        &[
            [0., 0., 0.],
            [10., 0., 0.],
            [10., 10., 5.],
            [0., 10., 0.],
            [5., 5., 9.],
        ],
        false,
    );
    let flat = item(K::CurvePlanarCheck, &[bent, Value::Number(0.01)]).unwrap();
    assert_eq!(numbers(&flat), vec![0.]);
    for (p, expect) in [([5., 5., 0.], 2.), ([20., 5., 0.], 0.), ([10., 5., 0.], 1.)] {
        let r = item(K::PointInCurve, &[square(), Value::Point(p)]).unwrap();
        assert_eq!(numbers(&r), vec![expect]);
    }
}

#[test]
fn distance_and_self_intersection() {
    let a = poly(&[[0., 0., 0.], [10., 0., 0.]], false);
    let b = poly(&[[0., 3., 0.], [10., 3., 0.]], false);
    let d = item(K::CurveDistance, &[a, b]).unwrap();
    assert!((numbers(&d)[0] - 3.).abs() < 1e-9);
    let bow = poly(
        &[[0., 0., 0.], [10., 10., 0.], [10., 0., 0.], [0., 10., 0.]],
        false,
    );
    let hits = item(K::CurveSelfIntersection, &[bow, Value::Number(0.001)]).unwrap();
    assert_eq!(hits.len(), 1);
    match &hits[0] {
        Value::Point(p) => assert!((p[0] - 5.).abs() < 1e-6 && (p[1] - 5.).abs() < 1e-6),
        other => panic!("{other:?}"),
    }
}

#[test]
fn chord_division_dashes_and_contours() {
    let line = poly(&[[0., 0., 0.], [10., 0., 0.]], false);
    let pts = item(K::CurveDivideDistance, &[line.clone(), Value::Number(2.5)]).unwrap();
    assert_eq!(pts.len(), 5);
    let dashes = item(
        K::CurveDashPattern,
        &[
            line.clone(),
            Value::Number(2.),
            Value::Number(1.),
            Value::Number(0.),
        ],
    )
    .unwrap();
    assert_eq!(dashes.len(), 4);
    let tall = poly(&[[0., 0., 0.], [0., 0., 10.]], false);
    let c = item(
        K::CurveContour,
        &[
            tall,
            Value::Number(2.),
            Value::Number(0.5),
            Value::Number(2.),
        ],
    )
    .unwrap();
    assert_eq!(c.len(), 5);
    let halves = item(
        K::CurveSplitByPlane,
        &[line, Value::Number(0.), Value::Number(4.)],
    )
    .unwrap();
    assert_eq!(halves.len(), 2);
}

#[test]
fn trim_extend_fillet_seam() {
    let line = poly(&[[0., 0., 0.], [10., 0., 0.]], false);
    let trimmed = item(
        K::CurveTrimEnds,
        &[line.clone(), Value::Number(1.), Value::Number(2.)],
    )
    .unwrap();
    match &trimmed[0] {
        Value::Curve(c) => {
            assert!((c.points[0][0] - 1.).abs() < 1e-9);
            assert!((c.points[1][0] - 8.).abs() < 1e-9);
        }
        other => panic!("{other:?}"),
    }
    let longer = item(
        K::CurveExtend,
        &[line, Value::Number(1.), Value::Number(2.)],
    )
    .unwrap();
    match &longer[0] {
        Value::Curve(c) => {
            assert!((c.points[0][0] + 1.).abs() < 1e-9);
            assert!((c.points[c.points.len() - 1][0] - 12.).abs() < 1e-9);
        }
        other => panic!("{other:?}"),
    }
    let rounded = item(
        K::PolylineFillet,
        &[square(), Value::Number(2.), Value::Number(8.)],
    )
    .unwrap();
    match &rounded[0] {
        Value::Curve(c) => {
            assert!(c.closed && c.points.len() == 36);
            // Every rounded point stays inside the original square.
            assert!(c.points.iter().all(|p| p[0] >= -1e-9 && p[0] <= 10. + 1e-9));
        }
        other => panic!("{other:?}"),
    }
    let moved = item(K::CurveSeam, &[square(), Value::Number(0.125)]).unwrap();
    match &moved[0] {
        Value::Curve(c) => {
            assert!((c.points[0][0] - 5.).abs() < 1e-9 && c.points[0][1].abs() < 1e-9)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn catenary_hangs_below_and_arc_reaches_end() {
    let r = item(
        K::CurveCatenary,
        &[
            Value::Point([0., 0., 0.]),
            Value::Point([10., 0., 0.]),
            Value::Number(14.),
            Value::Number(40.),
        ],
    )
    .unwrap();
    match &r[0] {
        Value::Curve(c) => {
            let low = c.points.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
            assert!(low < -1.);
            let end = c.points[c.points.len() - 1];
            assert!((end[0] - 10.).abs() < 1e-9 && end[2].abs() < 1e-6);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        item(
            K::CurveCatenary,
            &[
                Value::Point([0., 0., 0.]),
                Value::Point([10., 0., 0.]),
                Value::Number(5.),
                Value::Number(8.)
            ]
        )
        .is_err()
    );
    let arc = item(
        K::ArcStartEndTangent,
        &[
            Value::Point([0., 0., 0.]),
            Value::Point([10., 10., 0.]),
            Value::Point([1., 0., 0.]),
        ],
    )
    .unwrap();
    match &arc[0] {
        Value::Curve(c) => {
            let end = c.points[c.points.len() - 1];
            assert!((end[0] - 10.).abs() < 1e-6 && (end[1] - 10.).abs() < 1e-6);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn fitting_lists() {
    let pts: Vec<Value> = (0..20)
        .map(|k| {
            let t = k as f64 * 0.3;
            Value::Point([5. * t.cos() + 2., 5. * t.sin() - 1., 0.])
        })
        .collect();
    let radius = run_list(K::CurveFitCircle, &[&pts], &|| false).unwrap();
    assert_eq!(radius.len(), 1);
    let circle = Value::Curve(match &radius[0] {
        Value::Curve(c) => c.clone(),
        other => panic!("{other:?}"),
    });
    let r = item(K::CurveCircleRadius, std::slice::from_ref(&circle)).unwrap();
    assert!((numbers(&r)[0] - 5.).abs() < 1e-3);
    let line_pts: Vec<Value> = (0..5)
        .map(|k| Value::Point([k as f64, 2. * k as f64, 0.]))
        .collect();
    let line = run_list(K::CurveFitLine, &[&line_pts], &|| false).unwrap();
    match &line[0] {
        Value::Curve(c) => {
            assert!((c.points[0][0] - 0.).abs() < 1e-9 || (c.points[0][0] - 4.).abs() < 1e-9)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn surfaces_from_grid_and_tiles() {
    let pts: Vec<Value> = (0..4)
        .flat_map(|x| {
            (0..3).map(move |y| Value::Point([x as f64 * 10., y as f64 * 10., (x * y) as f64]))
        })
        .collect();
    let counts = [Value::Number(4.)];
    let degree = [Value::Number(1.)];
    let s = run_list(K::SurfaceFromGrid, &[&pts, &counts, &degree], &|| false).unwrap();
    assert!(matches!(s[0], Value::Surface(_)));
    let tiles = item(
        K::SurfaceTiles,
        &[
            s[0].clone(),
            Value::Number(2.),
            Value::Number(2.),
            Value::Number(4.),
        ],
    )
    .unwrap();
    assert_eq!(tiles.len(), 4);
    let uv = item(
        K::SurfaceClosestUv,
        &[s[0].clone(), Value::Point([0., 0., 0.])],
    )
    .unwrap();
    let uv = numbers(&uv);
    assert!(uv[0] < 1e-6 && uv[1] < 1e-6);
    let bad = run_list(
        K::SurfaceFromGrid,
        &[&pts, &[Value::Number(5.)], &degree],
        &|| false,
    );
    assert!(bad.is_err());
}

#[test]
fn nodes_stop_when_cancelled() {
    let refs = [square(), Value::Number(1.)];
    let r: Vec<&Value> = refs.iter().collect();
    assert!(run_item(K::PolylineSmooth, &r, &|| true).is_err());
}
