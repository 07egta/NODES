use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_curve_surface::{run_item, run_list};
use nodes::model::{Curve, NodeKind as K, Value};
use nodes::model::{Graph, NodeId};
use nodes::persistence::{Project, decode_project};
use nodes::surface_kernel::{NurbsSurface, PlaneSurface, Surface, SurfaceValue};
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

fn point_coordinates(value: &Value) -> [f64; 3] {
    match value {
        Value::Point(point) => *point,
        other => panic!("expected point, got {other:?}"),
    }
}

fn assert_point_near(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() <= tolerance,
            "axis {axis}: {actual:?} vs {expected:?} (tol {tolerance})"
        );
    }
}

fn assert_segment_proximity(
    a: [[f64; 3]; 2],
    b: [[f64; 3]; 2],
    expected_a: [f64; 3],
    expected_b: [f64; 3],
    expected_distance: f64,
    tolerance: f64,
) {
    let curve_a = poly(&a, false);
    let curve_b = poly(&b, false);
    let distance = numbers(
        &item(K::CurveDistance, &[curve_a.clone(), curve_b.clone()]).unwrap(),
    )[0];
    assert!(
        (distance - expected_distance).abs() <= tolerance,
        "distance {distance} vs {expected_distance} (tol {tolerance})"
    );

    let nearest = item(K::CurveNearestPoints, &[curve_a, curve_b]).unwrap();
    assert_eq!(nearest.len(), 2);
    let actual_a = point_coordinates(&nearest[0]);
    let actual_b = point_coordinates(&nearest[1]);
    assert_point_near(actual_a, expected_a, tolerance);
    assert_point_near(actual_b, expected_b, tolerance);

    let measured = (actual_a[0] - actual_b[0])
        .hypot(actual_a[1] - actual_b[1])
        .hypot(actual_a[2] - actual_b[2]);
    assert!(
        (measured - distance).abs() <= tolerance,
        "nearest-point distance {measured} disagrees with Curve Distance {distance}"
    );
}

#[test]
fn analytic_segment_proximity_covers_skew_parallel_collinear_endpoints_and_degeneracy() {
    // Skew supporting lines: the interior nearest pair is separated in Z.
    assert_segment_proximity(
        [[0., 0., 0.], [4., 0., 0.]],
        [[2., -1., 3.], [2., 2., 3.]],
        [2., 0., 0.],
        [2., 0., 3.],
        3.,
        1e-10,
    );

    // Reversing both segment directions and swapping the inputs preserves the
    // geometric pair while keeping the two output points in input order.
    assert_segment_proximity(
        [[4., 0., 0.], [0., 0., 0.]],
        [[2., 2., 3.], [2., -1., 3.]],
        [2., 0., 0.],
        [2., 0., 3.],
        3.,
        1e-10,
    );
    assert_segment_proximity(
        [[2., -1., 3.], [2., 2., 3.]],
        [[0., 0., 0.], [4., 0., 0.]],
        [2., 0., 3.],
        [2., 0., 0.],
        3.,
        1e-10,
    );

    // Parallel, disjoint finite segments have an endpoint-to-endpoint minimum.
    assert_segment_proximity(
        [[0., 0., 0.], [1., 0., 0.]],
        [[3., 2., 0.], [4., 2., 0.]],
        [1., 0., 0.],
        [3., 2., 0.],
        8_f64.sqrt(),
        1e-10,
    );

    // Parallel segments with overlapping projections have an interior
    // continuum of minima; endpoint projections still find the exact gap.
    assert_segment_proximity(
        [[0., 0., 0.], [4., 0., 0.]],
        [[2., 2., 0.], [6., 2., 0.]],
        [4., 0., 0.],
        [4., 2., 0.],
        2.,
        1e-10,
    );

    // Collinear overlap has infinitely many zero-distance pairs; the solver's
    // deterministic boundary order selects the first endpoint pair found.
    assert_segment_proximity(
        [[0., 0., 0.], [4., 0., 0.]],
        [[2., 0., 0.], [6., 0., 0.]],
        [4., 0., 0.],
        [4., 0., 0.],
        0.,
        1e-10,
    );

    // Collinear but disjoint segments meet only at the closest endpoints.
    assert_segment_proximity(
        [[0., 0., 0.], [1., 0., 0.]],
        [[2., 0., 0.], [3., 0., 0.]],
        [1., 0., 0.],
        [2., 0., 0.],
        1.,
        1e-10,
    );

    // The supporting lines' closest pair lies outside both finite intervals.
    assert_segment_proximity(
        [[0., 0., 0.], [1., 0., 0.]],
        [[2., 1., 0.], [2., 3., 0.]],
        [1., 0., 0.],
        [2., 1., 0.],
        2_f64.sqrt(),
        1e-10,
    );

    // A zero-length segment is a point, not an invalid curve or an empty path.
    assert_segment_proximity(
        [[1., 2., 3.], [1., 2., 3.]],
        [[0., 2., 3.], [2., 2., 3.]],
        [1., 2., 3.],
        [1., 2., 3.],
        0.,
        1e-10,
    );

    // The degenerate segment is also handled in the second input position.
    assert_segment_proximity(
        [[0., 2., 3.], [2., 2., 3.]],
        [[1., 2., 3.], [1., 2., 3.]],
        [1., 2., 3.],
        [1., 2., 3.],
        0.,
        1e-10,
    );

    // Nonzero segments shorter than the old 1e-9 path-dedup threshold survive.
    assert_segment_proximity(
        [[0., 0., 0.], [1e-15, 0., 0.]],
        [[0., 2e-15, 0.], [1e-15, 2e-15, 0.]],
        [0., 0., 0.],
        [0., 2e-15, 0.],
        2e-15,
        1e-27,
    );

    // Shallow, nearly parallel lines still produce their analytic interior pair.
    let length = 2_f64.powi(20);
    let half_gap = 2_f64.powi(-5);
    assert_segment_proximity(
        [[0., 0., 0.], [length, 0., 0.]],
        [[0., -half_gap, 0.25], [length, half_gap, 0.25]],
        [length / 2., 0., 0.],
        [length / 2., 0., 0.25],
        0.25,
        1e-7,
    );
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

fn query(surface: &Surface, point: [f64; 3], stop: &dyn Fn() -> bool) -> Result<[f64; 2], String> {
    let value = Value::Surface(Arc::new(SurfaceValue::new(surface.clone(), &|| false)?));
    let vals = run_item(K::SurfaceClosestUv, &[&value, &Value::Point(point)], stop)?;
    Ok([vals[0].number()?, vals[1].number()?])
}

fn near(actual: [f64; 3], expected: [f64; 3], eps: f64) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= eps),
        "{actual:?} != {expected:?} (tol {eps})"
    );
}

fn plane(spans: [f64; 3]) -> Surface {
    let [lo, knot, hi] = spans;
    Surface::nurbs(
        NurbsSurface::new(
            3,
            2,
            1,
            1,
            vec![lo, lo, knot, hi, hi],
            vec![-8., -8., 12., 12.],
            vec![
                [0., 0., 0.],
                [0., 10., 0.],
                [100., 0., 0.],
                [100., 10., 0.],
                [101., 0., 0.],
                [101., 10., 0.],
            ],
            vec![1.; 6],
        )
        .unwrap(),
    )
}

#[test]
fn uv_node_finds_narrow_knot_cell_in_normalized_coordinates() {
    for domain in [[0., 1e-12, 1.], [40., 40.000_001, 1040.]] {
        let surface = plane(domain);
        let uv = query(&surface, [25., 7.1, 5.], &|| false).unwrap();
        let expected_u = (domain[1] - domain[0]) / (domain[2] - domain[0]) / 4.;
        assert!((uv[0] - expected_u).abs() <= expected_u * 1e-7, "{uv:?}");
        assert!((uv[1] - 0.71).abs() < 1e-9, "{uv:?}");
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            [25., 7.1, 0.],
            1e-5,
        );
    }
}

#[test]
fn both_projection_modes_find_each_bounded_edge_corner_and_exact_knot() {
    let surface = plane([0., 1e-12, 1.]);
    for (xy, expected) in [
        ([-5., 7.1], [0., 7.1]),
        ([200., 7.1], [101., 7.1]),
        ([28., -5.], [28., 0.]),
        ([28., 20.], [28., 10.]),
        ([-5., -5.], [0., 0.]),
        ([-5., 20.], [0., 10.]),
        ([200., -5.], [101., 0.]),
        ([200., 20.], [101., 10.]),
        ([100., 7.1], [100., 7.1]),
    ] {
        let target = [xy[0], xy[1], 5.];
        let expected_xyz = [expected[0], expected[1], 0.];
        let uv = query(&surface, target, &|| false).unwrap();
        near(
            surface.evaluate(uv[0], uv[1]).unwrap().point,
            expected_xyz,
            1e-8,
        );
        near(
            surface
                .closest_point_cancellable(target, &|| false)
                .unwrap(),
            expected_xyz,
            1e-8,
        );
    }
}

#[test]
fn uv_node_uses_the_same_candidate_as_xyz_for_a_nonlinear_rational_surface() {
    let radius = 5.;
    let surface = Surface::nurbs(NurbsSurface::vase(radius, radius, radius, 7.).unwrap());
    let (s, c) = 0.37_f64.sin_cos();
    let target = [6. * c, 6. * s, 2.4];
    let expected = [radius * c, radius * s, 2.4];
    let uv = query(&surface, target, &|| false).unwrap();
    let evaluated = surface.evaluate(uv[0], uv[1]).unwrap().point;
    near(evaluated, expected, 1e-6);
    near(
        evaluated,
        surface
            .closest_point_cancellable(target, &|| false)
            .unwrap(),
        1e-12,
    );
}

#[test]
fn uv_node_keeps_analytic_primitive_fallback_and_cancellation() {
    let flat = Surface::from_plane(PlaneSurface::new([0.; 3], [8., 0., 0.], [0., 5., 0.]).unwrap());
    let uv = query(&flat, [3., 2., 1.], &|| false).unwrap();
    near(
        flat.evaluate(uv[0], uv[1]).unwrap().point,
        [3., 2., 0.],
        1e-6,
    );
    assert!(query(&plane([0., 1e-12, 1.]), [25., 7.1, 5.], &|| true).is_err());
}

fn node(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0.; 2]).unwrap()
}

fn get(result: &Evaluation, id: NodeId) -> &Value {
    result.outputs[&id]
        .as_ref()
        .unwrap()
        .branches
        .get(&vec![0])
        .unwrap()
        .first()
        .unwrap()
}

#[test]
fn open_polyline_with_only_pinned_ends_still_returns_a_curve() {
    for (points, expected_length) in [
        (vec![[0., 0.], [0.5, 0.]], 0.5),
        (vec![[0., 0.], [0.2, 0.1], [0.5, 0.1], [0.7, 0.]], 0.7),
    ] {
        let mut graph = Graph::default();
        let mut combined = None;
        for [x, y] in points {
            let p = node(&mut graph, K::Point);
            let params = &mut graph.node_mut(p).unwrap().params;
            params.insert("x".into(), x);
            params.insert("y".into(), y);
            combined = Some(if let Some(a) = combined {
                let merged = node(&mut graph, K::MergeTree);
                graph.connect(a, merged, "a").unwrap();
                graph.connect(p, merged, "b").unwrap();
                merged
            } else {
                p
            });
        }
        let curve = node(&mut graph, K::CurvePolyline);
        graph.connect(combined.unwrap(), curve, "points").unwrap();
        let collapse = node(&mut graph, K::PolylineCollapse);
        graph.connect(curve, collapse, "curve").unwrap();
        let begin = node(&mut graph, K::CurveStart);
        let end = node(&mut graph, K::CurveEnd);
        let length = node(&mut graph, K::CurveLength);
        for output in [begin, end, length] {
            graph.connect(collapse, output, "curve").unwrap();
        }

        let saved = serde_json::to_vec(&Project::new("Pinned endpoints", graph)).unwrap();
        let restored = decode_project(&saved).unwrap();
        let result = Evaluator::default().evaluate(&restored.graph, &|| false);
        let Value::Curve(c) = get(&result, collapse) else {
            panic!("expected curve")
        };
        assert!(!c.closed);
        assert_eq!(c.points, [[0., 0., 0.], [expected_length, 0., 0.]]);
        assert_eq!(get(&result, begin), &Value::Point([0.; 3]));
        assert_eq!(get(&result, end), &Value::Point([expected_length, 0., 0.]));
        assert!((get(&result, length).number().unwrap() - expected_length).abs() < 1e-12);
    }
}

#[test]
fn collapse_keeps_other_open_and_closed_behavior() {
    for (points, closed, expected) in [
        (
            vec![[0., 0., 0.], [0.2, 0., 0.], [2., 1., 0.], [2.1, 1., 0.]],
            false,
            vec![[0., 0., 0.], [2.1, 1., 0.]],
        ),
        (
            vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
            true,
            vec![[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]],
        ),
    ] {
        let curve = Value::Curve(Arc::new(Curve {
            points,
            closed,
            geometry: None,
        }));
        let result = run_item(K::PolylineCollapse, &[&curve, &Value::Number(1.)], &|| {
            false
        })
        .unwrap();
        let Value::Curve(curve) = &result[0] else {
            panic!("expected curve")
        };
        assert_eq!(curve.closed, closed);
        assert_eq!(curve.points, expected);
    }
}
