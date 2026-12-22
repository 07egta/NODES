use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

fn precise(points: &[[f64; 3]]) -> (Value, Arc<Curve>) {
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.to_vec(), false).unwrap());
    let curve = Arc::new(Curve {
        points: points.to_vec(),
        closed: false,
        geometry: Some(geometry),
    });
    (Value::Curve(Arc::clone(&curve)), curve)
}

fn split(value: &Value, axis: f64, position: f64) -> Vec<Value> {
    run_item(
        K::CurveSplitByPlane,
        &[value, &Value::Number(axis), &Value::Number(position)],
        &|| false,
    )
    .unwrap()
}

fn assert_original(output: &[Value], original: &Arc<Curve>) {
    assert_eq!(output.len(), 1);
    let Value::Curve(curve) = &output[0] else {
        panic!("expected one curve, got {:?}", output[0]);
    };
    assert!(Arc::ptr_eq(original, curve));
    assert!(curve.geometry.is_some());
}

#[test]
fn endpoint_only_touches_preserve_exact_curve_on_both_sides() {
    // One endpoint on the plane, all other samples on one side.
    for points in [
        [[0., 0., 0.], [-1., 1., 0.], [-2., 0., 0.]],
        [[0., 0., 0.], [1., 1., 0.], [2., 0., 0.]],
    ] {
        let (value, original) = precise(&points);
        assert_original(&split(&value, 0., 0.), &original);
    }

    // Both endpoints on the plane, with the interior on one side.
    for points in [
        [[0., 0., 0.], [-1., 1., 0.], [0., 2., 0.]],
        [[0., 0., 0.], [1., 1., 0.], [0., 2., 0.]],
    ] {
        let (value, original) = precise(&points);
        assert_original(&split(&value, 0., 0.), &original);
    }
}

#[test]
fn endpoint_touch_does_not_hide_an_interior_crossing() {
    let (value, original) = precise(&[[0., 0., 0.], [-1., 0., 0.], [1., 0., 0.]]);
    let output = split(&value, 0., 0.);
    assert_eq!(output.len(), 2);
    for value in &output {
        let Value::Curve(curve) = value else {
            panic!("expected curve, got {value:?}");
        };
        assert!(!Arc::ptr_eq(&original, curve));
    }
}

fn points(value: &Value) -> Vec<[f64; 3]> {
    match value {
        Value::Curve(curve) => curve.points.clone(),
        other => panic!("expected curve, got {other:?}"),
    }
}

fn assert_piece(value: &Value, expected: &[[f64; 3]]) {
    let points = points(value);
    assert_eq!(points, expected);
    assert!(points.windows(2).all(|w| w[0] != w[1]));
}

fn assert_pieces(output: &[Value], expected: &[Vec<[f64; 3]>]) {
    assert_eq!(output.len(), expected.len());
    for (value, expected) in output.iter().zip(expected) {
        assert_piece(value, expected);
    }
}

#[test]
fn boundary_overlaps_are_symmetric() {
    for exit in [-1., 1.] {
        let (start_value, _) = precise(&[[0., 0., 0.], [1., 0., 0.], [2., 0., exit]]);
        assert_pieces(
            &split(&start_value, 2., 0.),
            &[
                vec![[0., 0., 0.], [1., 0., 0.]],
                vec![[1., 0., 0.], [2., 0., exit]],
            ],
        );

        let (end_value, _) = precise(&[[-1., 0., exit], [0., 0., 0.], [1., 0., 0.]]);
        assert_pieces(
            &split(&end_value, 2., 0.),
            &[
                vec![[-1., 0., exit], [0., 0., 0.]],
                vec![[0., 0., 0.], [1., 0., 0.]],
            ],
        );
    }
}

#[test]
fn multi_vertex_overlap_keeps_every_plane_vertex() {
    for exit in [-1., 1.] {
        let (value, _) = precise(&[
            [-1., 0., -1.],
            [0., 0., 0.],
            [1., 0., 0.],
            [2., 0., 0.],
            [3., 0., exit],
        ]);
        assert_pieces(
            &split(&value, 2., 0.),
            &[
                vec![[-1., 0., -1.], [0., 0., 0.]],
                vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
                vec![[2., 0., 0.], [3., 0., exit]],
            ],
        );
    }
}

#[test]
fn successive_tangencies_split_each_contact() {
    for side in [-1., 1.] {
        let (value, _) = precise(&[
            [-1., 0., side],
            [0., 0., 0.],
            [1., 0., side],
            [2., 0., 0.],
            [3., 0., side],
        ]);
        assert_pieces(
            &split(&value, 2., 0.),
            &[
                vec![[-1., 0., side], [0., 0., 0.]],
                vec![[0., 0., 0.], [1., 0., side], [2., 0., 0.]],
                vec![[2., 0., 0.], [3., 0., side]],
            ],
        );
    }
}

#[test]
fn reversal_preserves_piece_geometry() {
    let forward = [
        [-1., 0., -1.],
        [0., 0., 0.],
        [1., 0., 0.],
        [2., 0., 0.],
        [3., 0., -1.],
    ];
    let (value, _) = precise(&forward);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[-1., 0., -1.], [0., 0., 0.]],
            vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
            vec![[2., 0., 0.], [3., 0., -1.]],
        ],
    );

    let reversed = forward.iter().rev().copied().collect::<Vec<_>>();
    let (value, _) = precise(&reversed);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[3., 0., -1.], [2., 0., 0.]],
            vec![[2., 0., 0.], [1., 0., 0.], [0., 0., 0.]],
            vec![[0., 0., 0.], [-1., 0., -1.]],
        ],
    );
}

#[test]
fn fully_coplanar_open_path_returns_original() {
    let (value, original) = precise(&[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]]);
    assert_original(&split(&value, 2., 0.), &original);
}

#[test]
fn crossing_keeps_exact_plane_axis() {
    let (value, _) = precise(&[[0., 0., -1.], [0., 0., 1.]]);
    assert_pieces(
        &split(&value, 2., 0.1),
        &[
            vec![[0., 0., -1.], [0., 0., 0.1]],
            vec![[0., 0., 0.1], [0., 0., 1.]],
        ],
    );
}

#[test]
fn mirrored_tangent_contacts_split_both_sides() {
    for (input, expected) in [
        (
            [[-1., 0., -1.], [0., 0., 0.], [1., 0., -1.]],
            vec![
                vec![[-1., 0., -1.], [0., 0., 0.]],
                vec![[0., 0., 0.], [1., 0., -1.]],
            ],
        ),
        (
            [[-1., 0., 1.], [0., 0., 0.], [1., 0., 1.]],
            vec![
                vec![[-1., 0., 1.], [0., 0., 0.]],
                vec![[0., 0., 0.], [1., 0., 1.]],
            ],
        ),
    ] {
        let (value, _) = precise(&input);
        let output = split(&value, 2., 0.);
        assert_eq!(output.len(), 2);
        for (value, expected) in output.iter().zip(expected) {
            assert_piece(value, &expected);
        }
    }
}

#[test]
fn interior_coplanar_interval_is_isolated_for_both_exits() {
    for exit in [-1., 1.] {
        let (value, _) = precise(&[[-1., 0., -1.], [0., 0., 0.], [1., 0., 0.], [2., 0., exit]]);
        let output = split(&value, 2., 0.);
        assert_eq!(output.len(), 3);
        assert_piece(&output[0], &[[-1., 0., -1.], [0., 0., 0.]]);
        assert_piece(&output[1], &[[0., 0., 0.], [1., 0., 0.]]);
        assert_piece(&output[2], &[[1., 0., 0.], [2., 0., exit]]);
    }
}

#[test]
fn crossing_still_matches_the_two_piece_control() {
    let (value, _) = precise(&[[-1., 0., -1.], [1., 0., 1.]]);
    let output = split(&value, 2., 0.);
    assert_eq!(output.len(), 2);
    assert_piece(&output[0], &[[-1., 0., -1.], [0., 0., 0.]]);
    assert_piece(&output[1], &[[0., 0., 0.], [1., 0., 1.]]);
}

#[test]
fn no_hit_returns_the_original_curve_value() {
    let (value, original) = precise(&[[-1., 0., 1.], [1., 0., 2.]]);
    assert_original(&split(&value, 2., 0.), &original);
}

#[test]
fn near_endpoint_crossings_below_resolution_return_the_original_value() {
    // A crossing within 1e-9 of an endpoint leaves only one usable piece
    // after the resolution filter. NODES returns the original exact Value
    // rather than a single shortened polyline. This is a NODES policy, not a
    // RhinoCommon claim.
    for points in [
        [[0., 0., -1e-10], [0., 0., 1.]],
        [[0., 0., 1.], [0., 0., -1e-10]],
        [[0., 0., 1e-10], [0., 0., -1.]],
        [[0., 0., -1.], [0., 0., 1e-10]],
    ] {
        let (value, original) = precise(&points);
        assert_original(&split(&value, 2., 0.), &original);
    }
}

#[test]
fn crossings_above_resolution_split_both_directions() {
    // 2e-9 is above the split resolution, so the short near-endpoint piece is
    // usable and both traversal directions produce a true two-piece split
    // with the plane coordinate kept exact.
    for (points, expected) in [
        (
            [[0., 0., -2e-9], [0., 0., 1.]],
            [
                [[0., 0., -2e-9], [0., 0., 0.]],
                [[0., 0., 0.], [0., 0., 1.]],
            ],
        ),
        (
            [[0., 0., 1.], [0., 0., -2e-9]],
            [
                [[0., 0., 1.], [0., 0., 0.]],
                [[0., 0., 0.], [0., 0., -2e-9]],
            ],
        ),
        (
            [[0., 0., 2e-9], [0., 0., -1.]],
            [
                [[0., 0., 2e-9], [0., 0., 0.]],
                [[0., 0., 0.], [0., 0., -1.]],
            ],
        ),
        (
            [[0., 0., -1.], [0., 0., 2e-9]],
            [
                [[0., 0., -1.], [0., 0., 0.]],
                [[0., 0., 0.], [0., 0., 2e-9]],
            ],
        ),
    ] {
        let (value, _) = precise(&points);
        let output = split(&value, 2., 0.);
        assert_eq!(output.len(), 2);
        assert_piece(&output[0], &expected[0]);
        assert_piece(&output[1], &expected[1]);
    }
}

fn reversed(points: &[[f64; 3]]) -> Vec<[f64; 3]> {
    points.iter().rev().copied().collect()
}

fn assert_original_both_directions(points: &[[f64; 3]]) {
    let (value, original) = precise(points);
    assert_original(&split(&value, 2., 0.), &original);
    let backward = reversed(points);
    let (value, original) = precise(&backward);
    assert_original(&split(&value, 2., 0.), &original);
}

#[test]
fn discarded_open_fragments_return_the_original_value() {
    // A: subthreshold fragment at the start.
    assert_original_both_directions(&[[0., 0., -1e-10], [0., 0., 1.], [0., 0., -1.], [0., 0., 1.]]);
    // B: subthreshold fragment at the end.
    assert_original_both_directions(&[[0., 0., 1.], [0., 0., -1.], [0., 0., 1e-10]]);
    // C: subthreshold fragments at both ends.
    assert_original_both_directions(&[
        [0., 0., -1e-10],
        [0., 0., 1.],
        [0., 0., -1.],
        [0., 0., 1e-10],
    ]);
    // D: interior subthreshold spike between two long pieces.
    assert_original_both_directions(&[[-1., 0., -1.], [0., 0., 1e-10], [1., 0., -1.]]);
    // D': axis-aligned Q,V,Q spike.
    assert_original_both_directions(&[[0., 0., -1.], [0., 0., 1e-10], [0., 0., -1.]]);
    // F: combined end fragment plus a near-cut vertex.
    assert_original_both_directions(&[
        [0., 0., -1.],
        [0., 0., -1e-10],
        [0., 0., 1.],
        [0., 0., -1.],
        [0., 0., 1e-10],
    ]);
}

#[test]
fn near_cut_vertices_keep_the_exact_plane_and_vertex() {
    // E: a long piece ends with a vertex 1e-10 below the plane, then the
    // crossing. Exact-repeat dedup keeps both the vertex and the cut point.
    let (value, _) = precise(&[[0., 0., -1.], [0., 0., -1e-10], [0., 0., 1.]]);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[0., 0., -1.], [0., 0., -1e-10], [0., 0., 0.]],
            vec![[0., 0., 0.], [0., 0., 1.]],
        ],
    );
    // The reversed traversal keeps the near-cut vertex on the second piece.
    let (value, _) = precise(&[[0., 0., 1.], [0., 0., -1e-10], [0., 0., -1.]]);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[0., 0., 1.], [0., 0., 0.]],
            vec![[0., 0., 0.], [0., 0., -1e-10], [0., 0., -1.]],
        ],
    );
    // Mirror the near-cut vertex above the plane.
    let (value, _) = precise(&[[0., 0., 1.], [0., 0., 1e-10], [0., 0., -1.]]);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[0., 0., 1.], [0., 0., 1e-10], [0., 0., 0.]],
            vec![[0., 0., 0.], [0., 0., -1.]],
        ],
    );
    let (value, _) = precise(&[[0., 0., -1.], [0., 0., 1e-10], [0., 0., 1.]]);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[0., 0., -1.], [0., 0., 0.]],
            vec![[0., 0., 0.], [0., 0., 1e-10], [0., 0., 1.]],
        ],
    );
}

#[test]
fn valid_open_cuts_are_not_rejected_by_the_completeness_check() {
    // Ordinary crossing, both directions.
    for (points, expected) in [
        (
            [[0., 0., -1.], [0., 0., 1.]],
            [[[0., 0., -1.], [0., 0., 0.]], [[0., 0., 0.], [0., 0., 1.]]],
        ),
        (
            [[0., 0., 1.], [0., 0., -1.]],
            [[[0., 0., 1.], [0., 0., 0.]], [[0., 0., 0.], [0., 0., -1.]]],
        ),
    ] {
        let (value, _) = precise(&points);
        let output = split(&value, 2., 0.);
        assert_eq!(output.len(), 2);
        assert_piece(&output[0], &expected[0]);
        assert_piece(&output[1], &expected[1]);
    }

    // Interior coplanar interval remains three pieces.
    let (value, _) = precise(&[[-1., 0., -1.], [0., 0., 0.], [1., 0., 0.], [2., 0., 1.]]);
    let output = split(&value, 2., 0.);
    assert_eq!(output.len(), 3);
    assert_piece(&output[0], &[[-1., 0., -1.], [0., 0., 0.]]);
    assert_piece(&output[1], &[[0., 0., 0.], [1., 0., 0.]]);
    assert_piece(&output[2], &[[1., 0., 0.], [2., 0., 1.]]);
}

#[test]
fn open_on_plane_subresolution_samples_are_preserved() {
    // Both interior on-plane vertices are distinct input samples 1e-10 apart.
    // dense_path merges that pair at 1e-9 and drops one of them; open split
    // sampling must keep all distinct vertices on the coincident interval.
    let forward = [
        [-1., 0., -1.],
        [0., 0., 0.],
        [1e-10, 0., 0.],
        [1., 0., 0.],
        [2., 0., 1.],
    ];
    let (value, _) = precise(&forward);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[-1., 0., -1.], [0., 0., 0.]],
            vec![[0., 0., 0.], [1e-10, 0., 0.], [1., 0., 0.]],
            vec![[1., 0., 0.], [2., 0., 1.]],
        ],
    );

    let backward = reversed(&forward);
    let (value, _) = precise(&backward);
    assert_pieces(
        &split(&value, 2., 0.),
        &[
            vec![[2., 0., 1.], [1., 0., 0.]],
            vec![[1., 0., 0.], [1e-10, 0., 0.], [0., 0., 0.]],
            vec![[0., 0., 0.], [-1., 0., -1.]],
        ],
    );
}

#[test]
fn input_errors_keep_main_axis_before_curve() {
    // main's CurveSplitByPlane evaluates axis(1) -> position(2) -> curve(0).
    // With both axis and curve invalid, the axis error must win as on main.
    let invalid_curve = Value::Number(0.);
    let error = run_item(
        K::CurveSplitByPlane,
        &[&invalid_curve, &Value::Number(9.), &Value::Number(0.)],
        &|| false,
    )
    .unwrap_err();
    assert_eq!(
        error,
        "平面の向きは 0（X）・1（Y）・2（Z）のどれかにしてください。"
    );

    // With a valid axis but invalid position, the position error also wins
    // over the invalid curve, matching main's full input order.
    let invalid_position = Value::Point([0., 0., 0.]);
    let error = run_item(
        K::CurveSplitByPlane,
        &[&invalid_curve, &Value::Number(2.), &invalid_position],
        &|| false,
    )
    .unwrap_err();
    assert_eq!(error, "数値を接続してください。");
}
