//! Closed-curve `CurveSplitByPlane` regressions.
//!
//! NODES policy: an isolated contact returns the original exact curve for both
//! sides; sub-resolution fragments are all-or-nothing; usable pieces keep exact
//! plane cut points and distinct near-cut vertices. A fully coplanar closed path
//! is a no-op, while a maximal on-plane run is a coincident interval whose entry
//! and exit visits are cut boundaries. Near-seam sampling uses
//! `curve_plane_sample_path` so the exact appended seam survives. This is not a
//! RhinoCommon parity claim.

use nodes::curve_geometry::{CurveGeometry, NurbsCurve};
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

type P = [f64; 3];

const R: f64 = 2.;

fn closed_poly(points: &[P]) -> (Value, Arc<Curve>) {
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.to_vec(), true).unwrap());
    let curve = Arc::new(Curve {
        points: points.to_vec(),
        closed: true,
        geometry: Some(geometry),
    });
    (Value::Curve(Arc::clone(&curve)), curve)
}

fn analytic_circle() -> (Value, Arc<Curve>) {
    let geometry = CurveGeometry::arc([0., 0., 0.], [R, 0., 0.], [0., R, 0.], 0., TAU).unwrap();
    let curve = Arc::new(Curve {
        points: geometry.preview(32, &|| false).unwrap(),
        closed: true,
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
    assert!(curve.closed);
    assert!(curve.geometry.is_some());
}

fn assert_original_both_directions(points: &[P]) {
    let (value, original) = closed_poly(points);
    assert_original(&split(&value, 2., 0.), &original);
    let reversed: Vec<P> = points.iter().rev().copied().collect();
    let (value, original) = closed_poly(&reversed);
    assert_original(&split(&value, 2., 0.), &original);
}

fn piece_points(output: &[Value]) -> Vec<Vec<P>> {
    output
        .iter()
        .map(|value| match value {
            Value::Curve(curve) => curve.points.clone(),
            other => panic!("expected curve, got {other:?}"),
        })
        .collect()
}

fn assert_piece(value: &Value, expected: &[P]) {
    let Value::Curve(curve) = value else {
        panic!("expected curve, got {value:?}");
    };
    assert_eq!(curve.points.as_slice(), expected);
}

fn assert_pieces(output: &[Value], expected: &[Vec<P>]) {
    assert_eq!(output.len(), expected.len());
    for (value, expected) in output.iter().zip(expected) {
        assert_piece(value, expected);
    }
}

fn assert_cyclic_pieces(output: &[Value], count: usize, axis: usize, position: f64) {
    let pieces = piece_points(output);
    assert_eq!(pieces.len(), count);
    for piece in &pieces {
        assert!(piece.len() >= 2);
        assert_eq!(piece.first().unwrap()[axis], position);
        assert_eq!(piece.last().unwrap()[axis], position);
        assert!(piece.windows(2).all(|w| w[0] != w[1]));
    }
    for (i, piece) in pieces.iter().enumerate() {
        assert_eq!(
            piece.last(),
            pieces[(i + 1) % pieces.len()].first(),
            "pieces {i} and {} are disconnected",
            (i + 1) % pieces.len()
        );
    }
}

#[test]
fn closed_single_contacts_keep_the_original_exact_value() {
    // Seam and non-seam contacts, below and above, forward and reversed.
    assert_original_both_directions(&[[0., 0., 0.], [1., 0., -1.], [0., 0., -1.], [-1., 0., -1.]]);
    assert_original_both_directions(&[[0., 0., 0.], [1., 0., 1.], [0., 0., 1.], [-1., 0., 1.]]);
    assert_original_both_directions(&[[-1., 0., -1.], [0., 0., 0.], [1., 0., -1.], [0., 0., -2.]]);
    assert_original_both_directions(&[[-1., 0., 1.], [0., 0., 0.], [1., 0., 1.], [0., 0., 2.]]);
}

fn assert_near_cut(points: &[P], near_z: f64) {
    for direction in [
        points.to_vec(),
        points.iter().rev().copied().collect::<Vec<_>>(),
    ] {
        let (value, _) = closed_poly(&direction);
        let output = split(&value, 2., 0.);
        assert_cyclic_pieces(&output, 2, 2, 0.);
        let all: Vec<P> = piece_points(&output).into_iter().flatten().collect();
        assert!(all.contains(&[0., 0., near_z]));
        assert!(all.contains(&[0., 0., 0.]));
    }
}

#[test]
fn closed_near_cut_vertex_keeps_exact_cut_and_near_vertex() {
    assert_near_cut(
        &[
            [-1., 0., -1.],
            [0., 0., -1e-10],
            [0., 0., 1.],
            [-2., 0., -1.],
        ],
        -1e-10,
    );
    assert_near_cut(
        &[[-1., 0., 1.], [0., 0., 1e-10], [0., 0., -1.], [-2., 0., 1.]],
        1e-10,
    );
}

#[test]
fn closed_eight_point_zero_output_returns_the_original_value() {
    // Each 3D edge is above 1e-9, but the plane crosses every edge and every
    // reconstructed piece has only sub-resolution half-edges.
    let edge = 1.2e-9;
    let z = 0.4e-9;
    let n = 8;
    let radius = edge / (2. * (PI / n as f64).sin());
    let points: Vec<P> = (0..n)
        .map(|k| {
            let angle = TAU * k as f64 / n as f64;
            [
                radius * angle.cos(),
                radius * angle.sin(),
                if k % 2 == 0 { z } else { -z },
            ]
        })
        .collect();

    let (value, original) = closed_poly(&points);
    assert_original(&split(&value, 2., 0.), &original);

    let reversed: Vec<P> = points.iter().rev().copied().collect();
    let (value, original) = closed_poly(&reversed);
    assert_original(&split(&value, 2., 0.), &original);
}

#[test]
fn closed_analytic_circle_contact_is_original_and_crossing_splits() {
    let (value, original) = analytic_circle();

    // Tangent at the seam and at the opposite point, plus a miss.
    assert_original(&split(&value, 0., R), &original);
    assert_original(&split(&value, 0., -R), &original);
    assert_original(&split(&value, 0., R + 1e-6), &original);

    // A true crossing returns exactly two sampled pieces with exact cut planes.
    let output = split(&value, 0., 0.);
    assert_cyclic_pieces(&output, 2, 0, 0.);
}

#[test]
fn closed_near_seam_polyline_keeps_exact_closure() {
    // The last distinct vertex is 1e-10 from the seam. dense_path would drop the
    // appended exact seam; curve_plane_sample_path keeps it while the two distant
    // true crossings still split.
    let input = [
        [0., 0., -1.],
        [1., 0., -2.],
        [2., 0., 1.],
        [3., 0., -1.],
        [1e-10, 0., -1.],
    ];
    for direction in [
        input.to_vec(),
        input.iter().rev().copied().collect::<Vec<_>>(),
    ] {
        let (value, _) = closed_poly(&direction);
        let output = split(&value, 2., 0.);
        assert_cyclic_pieces(&output, 2, 2, 0.);
        let all: Vec<P> = piece_points(&output).into_iter().flatten().collect();
        assert!(all.contains(&[0., 0., -1.]));
        assert!(all.contains(&[1e-10, 0., -1.]));
    }
}

#[test]
fn closed_analytic_near_seam_keeps_exact_closure() {
    // Check the full seam gap at the splitter's sampling density, not just Δy.
    let geometry = CurveGeometry::arc([0.; 3], [1e-5, 0., 0.], [0., 1e-8, 0.], 0., TAU).unwrap();
    let samples = geometry.preview(512, &|| false).unwrap();
    let first = samples[0];
    let last = samples.last().unwrap();
    let gap = (last[0] - first[0]).hypot(last[1] - first[1]);
    assert!(gap > 0. && gap <= 1e-9, "seam gap: {gap}");
    let curve = Arc::new(Curve {
        points: geometry.preview(32, &|| false).unwrap(),
        closed: true,
        geometry: Some(geometry),
    });
    let value = Value::Curve(Arc::clone(&curve));
    assert_cyclic_pieces(&split(&value, 1., 0.), 2, 1, 0.);
}

#[test]
fn closed_flag_with_open_analytic_geometry_returns_original() {
    // A closed flag on a genuinely open half-circle is inconsistent. Do not
    // synthesize a closure; the helper must keep the original exact Value.
    let geometry = CurveGeometry::arc([0., 0., 0.], [R, 0., 0.], [0., R, 0.], 0., PI).unwrap();
    let curve = Arc::new(Curve {
        points: geometry.preview(32, &|| false).unwrap(),
        closed: true,
        geometry: Some(geometry),
    });
    let value = Value::Curve(Arc::clone(&curve));
    assert_original(&split(&value, 0., 0.), &curve);
}

#[test]
fn closed_flag_with_open_degree_one_geometry_returns_original() {
    // Same inconsistency as above, but with degree-1 geometry: a closed flag
    // on a genuinely open polyline must not synthesize a closing edge. The
    // real open chain crosses z=0 once ([0, 0, 0]); only the phantom closing
    // segment [2, 0, 1] -> [-1, 0, -1] would add a second crossing and turn
    // this into a cyclic two-piece split.
    let points: [P; 3] = [[-1., 0., -1.], [1., 0., 1.], [2., 0., 1.]];
    let geometry = CurveGeometry::nurbs(NurbsCurve::polyline(points.to_vec(), false).unwrap());
    assert_eq!(geometry.as_nurbs().map(|n| n.degree()), Some(1));
    assert!(!geometry.closed().unwrap());
    let curve = Arc::new(Curve {
        points: points.to_vec(),
        closed: true,
        geometry: Some(geometry),
    });
    let value = Value::Curve(Arc::clone(&curve));
    assert_original(&split(&value, 2., 0.), &curve);
}

#[test]
fn closed_at_point_limit_oversized_piece_returns_original() {
    // 8192 distinct stored points (the sample-path limit) with a single
    // negative excursion at index 1. The two crossings on segments 0->1 and
    // 1->2 leave a 3-point piece and a large piece holding 8191 stored
    // vertices plus both exact cut points: 8193 points. That exceeds the
    // piece limit, so the split must fall back to the original exact Value
    // instead of propagating the point-count error.
    let points: Vec<P> = (0..8192)
        .map(|k| {
            if k == 1 {
                [1., 0., -1.]
            } else {
                [k as f64, 0., 1.]
            }
        })
        .collect();
    assert_eq!(points.len(), 8192);
    let (value, original) = closed_poly(&points);
    assert_original(&split(&value, 2., 0.), &original);
}

#[test]
fn closed_ordinary_crossings_preserve_the_1292_order() {
    let rect = [[0., 0., 0.], [4., 0., 0.], [4., 2., 0.], [0., 2., 0.]];
    let long = vec![[1., 0., 0.], [4., 0., 0.], [4., 2., 0.], [1., 2., 0.]];
    let short = vec![[1., 2., 0.], [0., 2., 0.], [0., 0., 0.], [1., 0., 0.]];

    let (value, _) = closed_poly(&rect);
    assert_pieces(&split(&value, 0., 1.), &[long.clone(), short.clone()]);

    let reversed: Vec<P> = rect.iter().rev().copied().collect();
    let mut long_rev = long;
    let mut short_rev = short;
    long_rev.reverse();
    short_rev.reverse();
    let (value, _) = closed_poly(&reversed);
    assert_pieces(&split(&value, 0., 1.), &[long_rev, short_rev]);

    let four = [[0., 0., 1.], [1., 0., -1.], [2., 0., 1.], [3., 0., -1.]];
    let expected = vec![
        vec![[0.5, 0., 0.], [1., 0., -1.], [1.5, 0., 0.]],
        vec![[1.5, 0., 0.], [2., 0., 1.], [2.5, 0., 0.]],
        vec![[2.5, 0., 0.], [3., 0., -1.], [1.5, 0., 0.]],
        vec![[1.5, 0., 0.], [0., 0., 1.], [0.5, 0., 0.]],
    ];
    let (value, _) = closed_poly(&four);
    assert_pieces(&split(&value, 2., 0.), &expected);

    let reversed: Vec<P> = four.iter().rev().copied().collect();
    let (value, _) = closed_poly(&reversed);
    assert_cyclic_pieces(&split(&value, 2., 0.), 4, 2, 0.);
}

#[test]
fn closed_coplanar_interval_is_isolated_as_nodes_policy() {
    // NODES policy, not a RhinoCommon claim: a maximal on-plane run is a
    // coincident interval and its entry/exit visits are cut boundaries.
    let input = [
        [0., 0., -1.],
        [1., 0., 0.],
        [2., 0., 0.],
        [3., 0., 1.],
        [4., 0., -1.],
    ];
    let expected = vec![
        vec![[1., 0., 0.], [2., 0., 0.]],
        vec![[2., 0., 0.], [3., 0., 1.], [3.5, 0., 0.]],
        vec![[3.5, 0., 0.], [4., 0., -1.], [0., 0., -1.], [1., 0., 0.]],
    ];
    let (value, _) = closed_poly(&input);
    assert_pieces(&split(&value, 2., 0.), &expected);

    let reversed: Vec<P> = input.iter().rev().copied().collect();
    let expected = vec![
        vec![[3.5, 0., 0.], [3., 0., 1.], [2., 0., 0.]],
        vec![[2., 0., 0.], [1., 0., 0.]],
        vec![[1., 0., 0.], [0., 0., -1.], [4., 0., -1.], [3.5, 0., 0.]],
    ];
    let (value, _) = closed_poly(&reversed);
    assert_pieces(&split(&value, 2., 0.), &expected);
}

#[test]
fn closed_coplanar_run_wrapping_the_seam_is_isolated() {
    // The on-plane run [3,0,0] -> [0,0,0] spans the original seam. The rotated
    // scan still treats it as one coincident interval.
    let input = [[0., 0., 0.], [1., 0., 1.], [2., 0., -1.], [3., 0., 0.]];
    let expected = vec![
        vec![[1.5, 0., 0.], [2., 0., -1.], [3., 0., 0.]],
        vec![[3., 0., 0.], [0., 0., 0.]],
        vec![[0., 0., 0.], [1., 0., 1.], [1.5, 0., 0.]],
    ];
    let (value, _) = closed_poly(&input);
    assert_pieces(&split(&value, 2., 0.), &expected);

    let reversed: Vec<P> = input.iter().rev().copied().collect();
    let expected = vec![
        vec![[1.5, 0., 0.], [1., 0., 1.], [0., 0., 0.]],
        vec![[0., 0., 0.], [3., 0., 0.]],
        vec![[3., 0., 0.], [2., 0., -1.], [1.5, 0., 0.]],
    ];
    let (value, _) = closed_poly(&reversed);
    assert_pieces(&split(&value, 2., 0.), &expected);
}

#[test]
fn closed_repeated_planar_coordinate_keeps_distinct_visits() {
    // The same world coordinate is visited at two different parameters. The
    // classifier must not coordinate-dedup the two contacts.
    let input = [[0., 0., 0.], [1., 0., 1.], [0., 0., 0.], [-1., 0., -1.]];
    let expected = vec![
        vec![[0., 0., 0.], [-1., 0., -1.], [0., 0., 0.]],
        vec![[0., 0., 0.], [1., 0., 1.], [0., 0., 0.]],
    ];
    let (value, _) = closed_poly(&input);
    assert_pieces(&split(&value, 2., 0.), &expected);

    let reversed: Vec<P> = input.iter().rev().copied().collect();
    let (value, _) = closed_poly(&reversed);
    let output = split(&value, 2., 0.);
    assert_cyclic_pieces(&output, 2, 2, 0.);
    let all: Vec<P> = piece_points(&output).into_iter().flatten().collect();
    assert!(all.contains(&[1., 0., 1.]));
    assert!(all.contains(&[-1., 0., -1.]));
}

#[test]
fn fully_coplanar_closed_path_is_a_no_op() {
    let (value, original) = closed_poly(&[[0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [3., 0., 0.]]);
    assert_original(&split(&value, 2., 0.), &original);
}

#[test]
fn closed_seam_on_plane_with_crossings_keeps_the_seam_boundary() {
    let input = [[0., 0., 0.], [1., 0., -1.], [2., 0., 1.], [3., 0., -1.]];
    let expected = vec![
        vec![[1.5, 0., 0.], [2., 0., 1.], [2.5, 0., 0.]],
        vec![[2.5, 0., 0.], [3., 0., -1.], [0., 0., 0.]],
        vec![[0., 0., 0.], [1., 0., -1.], [1.5, 0., 0.]],
    ];
    let (value, _) = closed_poly(&input);
    assert_pieces(&split(&value, 2., 0.), &expected);

    let reversed: Vec<P> = input.iter().rev().copied().collect();
    let expected = vec![
        vec![[2.5, 0., 0.], [2., 0., 1.], [1.5, 0., 0.]],
        vec![[1.5, 0., 0.], [1., 0., -1.], [0., 0., 0.]],
        vec![[0., 0., 0.], [3., 0., -1.], [2.5, 0., 0.]],
    ];
    let (value, _) = closed_poly(&reversed);
    assert_pieces(&split(&value, 2., 0.), &expected);
}
