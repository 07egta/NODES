//! Analytic numerical regressions for the existing point-only Curve–Plane node.
//! Contact/overlap event policy is owned by #535 / #950; this file isolates
//! micro-edge preservation and crossing reconstruction without changing ports.
use nodes::gh_curve_surface::run_item;
use nodes::model::{Curve, NodeKind as K, Value};
use std::sync::Arc;

fn hits(path: &[[f64; 3]], axis: usize, position: f64) -> Result<Vec<[f64; 3]>, String> {
    let c = Value::Curve(Arc::new(Curve {
        points: path.to_vec(),
        closed: false,
        geometry: None,
    }));
    let axis = Value::Number(axis as f64);
    let position = Value::Number(position);
    run_item(K::CurvePlaneIntersect, &[&c, &axis, &position], &|| false)?
        .into_iter()
        .map(|v| match v {
            Value::Point(p) => Ok(p),
            _ => panic!("unexpected output: {v:?}"),
        })
        .collect()
}

fn close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual:e} != {expected:e} (tolerance {tolerance:e})"
    );
}

#[test]
fn micro_edges_retain_two_distinct_crossings_in_curve_order() {
    for d in [1e-10, 1e-12, 1e-15] {
        // B -> C crosses at y=0. C -> D crosses at y=d/(2+d).
        // B and C are closer than the old 1e-9 vertex cleanup distance.
        let mut path = [[-2., -1., 0.], [-d, 0., 0.], [d, 0., 0.], [-2., 1., 0.]];
        let expected = d / (2. + d);
        for reversed in [false, true] {
            if reversed {
                path.reverse();
            }
            let result = hits(&path, 0, 0.).unwrap();
            assert_eq!(result.len(), 2, "d={d:e}, reversed={reversed}");
            let indices = if reversed { [1, 0] } else { [0, 1] };
            assert_eq!(result[indices[0]], [0., 0., 0.]);
            close(result[indices[1]][1], expected, expected * 1e-12);
            assert_eq!(result[indices[1]][0], 0.);
            assert_eq!(result[indices[1]][2], 0.);
            assert!(result[indices[1]][1] > 0.);
        }
    }
}

#[test]
fn near_plane_vertices_on_one_side_do_not_create_contacts() {
    for d in [1e-10, 1e-12, 1e-15] {
        for sign in [-1., 1.] {
            let path = [
                [sign, -1., 0.],
                [sign * d, 0., 0.],
                [sign * d, d, 0.],
                [sign, 1., 0.],
            ];
            assert!(hits(&path, 0, 0.).unwrap().is_empty());
        }
    }
}

#[test]
fn near_endpoint_interpolation_is_not_lost_when_reversed() {
    // x=-1 -> x=1e-18 and y=1e9 -> y=0:
    // the exact affine intersection is y=1e-9/(1+1e-18).
    let mut path = [[-1., 1e9, 0.], [1e-18, 0., 0.]];
    for reversed in [false, true] {
        if reversed {
            path.reverse();
        }
        let result = hits(&path, 0, 0.).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0][0], 0.);
        close(result[0][1], 1e-9, 1e-21);
        assert_eq!(result[0][2], 0.);
    }
}

#[test]
fn translated_plane_coordinate_is_exact_for_every_axis_and_direction() {
    for axis in 0..3 {
        let tangent = (axis + 1) % 3;
        let mut a = [0.; 3];
        let mut b = [0.; 3];
        a[axis] = -1e9;
        b[axis] = 1e9;
        b[tangent] = 2.;
        for path in [[a, b], [b, a]] {
            let result = hits(&path, axis, 0.1).unwrap();
            assert_eq!(result.len(), 1);
            assert_eq!(result[0][axis], 0.1);
            close(result[0][tangent], 1.0000000001, 1e-14);
            assert_eq!(result[0][(axis + 2) % 3], 0.);
        }
    }
}

#[test]
fn existing_exact_plane_and_degenerate_path_contract_remains() {
    assert!(
        hits(&[[0., 0., 0.], [0., 1., 0.]], 0, 0.)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        hits(&[[-1., 0., 0.], [0., 1., 0.]], 0, 0.).unwrap(),
        [[0., 1., 0.]]
    );
    // A tiny but nonzero transverse path is a real crossing: the micro-path
    // contract (tests/curve_plane_micro_path.rs) keeps it instead of
    // rejecting it as zero-length. Only an all-equal path is degenerate.
    assert_eq!(
        hits(&[[-1e-10, 0., 0.], [1e-10, 0., 0.]], 0, 0.).unwrap(),
        [[0., 0., 0.]]
    );
    assert!(hits(&[[1., 2., 3.], [1., 2., 3.]], 0, 0.).is_err());
}
