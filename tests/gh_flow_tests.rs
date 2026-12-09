use nodes::gh_flow::{is_kind, run_item};
use nodes::model::{Curve, Mesh, NodeKind as K, Value};
use std::sync::Arc;

fn curve(points: &[[f64; 3]], closed: bool) -> Value {
    Value::Curve(Arc::new(Curve {
        points: points.to_vec(),
        closed,
        geometry: None,
    }))
}

fn mesh(vertices: &[[f64; 3]], triangles: &[[u32; 3]]) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vertices.to_vec(),
        triangles: triangles.to_vec(),
    }))
}

fn item(kind: K, args: &[Value]) -> Result<Vec<Value>, String> {
    let refs: Vec<&Value> = args.iter().collect();
    run_item(kind, &refs, &|| false)
}

fn points_of(values: &[Value]) -> Vec<[f64; 3]> {
    match values.first() {
        Some(Value::Curve(c)) => c.points.clone(),
        _ => panic!("expected a curve"),
    }
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9)
}

/// Base along X from 0 to 10; target along Y from 0 to 20 (twice as long).
fn base_and_target() -> (Value, Value) {
    (
        curve(&[[0., 0., 0.], [10., 0., 0.]], false),
        curve(&[[0., 0., 0.], [0., 20., 0.]], false),
    )
}

#[test]
fn ids_are_snake_case_and_registered() {
    for (kind, id) in [
        (K::FlowMesh, "flow_mesh"),
        (K::FlowCurve, "flow_curve"),
        (K::PullCurveToMesh, "pull_curve_to_mesh"),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(K::all().contains(&kind));
        assert!(is_kind(kind));
        assert!(!kind.spec().description.is_empty());
    }
}

#[test]
fn flow_maps_points_on_the_base_to_the_scaled_target() {
    let (base, target) = base_and_target();
    let line = curve(&[[5., 0., 0.], [0., 0., 0.]], false);
    let out = item(K::FlowCurve, &[line, base, target]).unwrap();
    let pts = points_of(&out);
    assert!(close(pts[0], [0., 10., 0.]), "{pts:?}");
    assert!(close(pts[1], [0., 0., 0.]), "{pts:?}");
}

#[test]
fn flow_keeps_the_offset_from_the_base_curve() {
    let (base, target) = base_and_target();
    let line = curve(&[[5., 1., 0.], [6., 1., 0.]], false);
    let out = item(K::FlowCurve, &[line, base, target]).unwrap();
    let p = points_of(&out)[0];
    // The offset has length 1 in the frame, so the distance to the target point is 1.
    let d = ((p[0]).powi(2) + (p[1] - 10.).powi(2) + p[2].powi(2)).sqrt();
    assert!((d - 1.).abs() < 1e-9, "{p:?}");
}

#[test]
fn flow_mesh_keeps_faces_and_moves_vertices() {
    let (base, target) = base_and_target();
    let m = mesh(&[[5., 0., 0.], [0., 0., 0.], [10., 1., 0.]], &[[0, 1, 2]]);
    let out = item(K::FlowMesh, &[m, base, target]).unwrap();
    match out.first() {
        Some(Value::Mesh(m)) => {
            assert_eq!(m.triangles, vec![[0, 1, 2]]);
            assert!(close(m.vertices[0], [0., 10., 0.]));
            assert!(close(m.vertices[1], [0., 0., 0.]));
            // (10, 1, 0) sits at arc length 10 with offset 1, so it lands 1 away from (0, 20, 0).
            let p = m.vertices[2];
            let d = (p[0].powi(2) + (p[1] - 20.).powi(2) + p[2].powi(2)).sqrt();
            assert!((d - 1.).abs() < 1e-9, "{p:?}");
        }
        _ => panic!("expected a mesh"),
    }
}

#[test]
fn pull_moves_points_to_the_nearest_place_on_the_mesh() {
    let square = mesh(
        &[
            [-10., -10., 0.],
            [10., -10., 0.],
            [10., 10., 0.],
            [-10., 10., 0.],
        ],
        &[[0, 1, 2], [0, 2, 3]],
    );
    let above = curve(&[[1., 1., 5.], [2., 3., -4.]], false);
    let out = item(K::PullCurveToMesh, &[above, square]).unwrap();
    let pts = points_of(&out);
    assert!(close(pts[0], [1., 1., 0.]), "{pts:?}");
    assert!(close(pts[1], [2., 3., 0.]), "{pts:?}");
}

#[test]
fn bad_inputs_are_errors_not_panics() {
    let (base, _) = base_and_target();
    let flat = curve(&[[1., 1., 1.], [1., 1., 1.]], false);
    assert!(
        item(
            K::FlowCurve,
            &[curve(&[[1., 0., 0.]], false), base.clone(), flat]
        )
        .is_err()
    );
    assert!(item(K::FlowCurve, &[base.clone(), base.clone()]).is_err());
    let no_faces = mesh(&[[0., 0., 0.]], &[]);
    assert!(item(K::PullCurveToMesh, &[base, no_faces]).is_err());
    let bad_index = mesh(&[[0., 0., 0.]], &[[0, 1, 2]]);
    let line = curve(&[[0., 0., 0.], [1., 0., 0.]], false);
    assert!(item(K::PullCurveToMesh, &[line, bad_index]).is_err());
}
