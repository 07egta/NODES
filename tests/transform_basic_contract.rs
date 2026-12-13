//! Analytic basic-transform contracts through the public graph and frame APIs.
//! These are NODES tests, not a Rhino/Grasshopper runtime comparison.
use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_gaps::run_item;
use nodes::model::{Graph, Mesh, NodeId, NodeKind as K, Tree, Value};
use std::sync::Arc;

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() <= 1e-10, "{actual:?} != {expected:?}");
    }
}

fn add(graph: &mut Graph, kind: K, params: &[(&str, f64)]) -> NodeId {
    let id = graph.add(kind, [0.; 2]).unwrap();
    for &(key, value) in params {
        graph.node_mut(id).unwrap().params.insert(key.into(), value);
    }
    id
}

fn transform(graph: &mut Graph, source: NodeId, kind: K, params: &[(&str, f64)]) -> NodeId {
    let id = add(graph, kind, params);
    graph.connect(source, id, "geometry").unwrap();
    id
}

fn item(evaluation: &Evaluation, id: NodeId) -> &Value {
    let tree = evaluation.outputs[&id].as_ref().unwrap();
    assert_eq!(tree.item_count(), 1);
    tree.branches.values().flatten().next().unwrap()
}

fn point(value: &Value) -> [f64; 3] {
    let Value::Point(p) = value else {
        panic!("expected point, got {value:?}");
    };
    *p
}

fn mesh(value: &Value) -> &Mesh {
    let Value::Mesh(m) = value else {
        panic!("expected mesh, got {value:?}");
    };
    m
}

#[test]
fn basic_transform_graph_respects_order_and_inverse() {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Point, &[("x", 2.), ("y", 3.), ("z", 4.)]);
    let moved = transform(
        &mut graph,
        source,
        K::Move,
        &[("x", 1.), ("y", -2.), ("z", 3.)],
    );
    let rotated = transform(
        &mut graph,
        moved,
        K::Rotate,
        &[("angle", 90.), ("axis", 2.)],
    );
    let scaled = transform(&mut graph, rotated, K::Scale, &[("factor", 2.)]);
    let scaled_xyz = transform(
        &mut graph,
        scaled,
        K::ScaleXyz,
        &[("sx", 0.5), ("sy", 2.), ("sz", 0.25)],
    );
    let mirrored = transform(
        &mut graph,
        scaled_xyz,
        K::Mirror,
        &[("axis", 0.), ("keep", 0.)],
    );
    let sheared = transform(
        &mut graph,
        mirrored,
        K::Shear,
        &[("xz", 0.25), ("yz", -0.5)],
    );

    let mut back = sheared;
    for (kind, params) in [
        (K::Shear, &[("xz", -0.25), ("yz", 0.5)][..]),
        (K::Mirror, &[("axis", 0.), ("keep", 0.)][..]),
        (K::ScaleXyz, &[("sx", 2.), ("sy", 0.5), ("sz", 4.)][..]),
        (K::Scale, &[("factor", 0.5)][..]),
        (K::Rotate, &[("angle", -90.), ("axis", 2.)][..]),
        (K::Move, &[("x", -1.), ("y", 2.), ("z", -3.)][..]),
    ] {
        back = transform(&mut graph, back, kind, params);
    }

    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert!(!result.cancelled);
    for (node, expected) in [
        (moved, [3., 1., 7.]),
        (rotated, [-1., 3., 7.]),
        (scaled, [-2., 6., 14.]),
        (scaled_xyz, [-1., 12., 3.5]),
        (mirrored, [1., 12., 3.5]),
        (sheared, [1.875, 10.25, 3.5]),
        (back, [2., 3., 4.]),
    ] {
        near(point(item(&result, node)), expected);
    }
}

#[test]
fn shear_and_scale_normals_follow_inverse_transpose_and_mirror_keeps_winding() {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Box, &[]);
    let original = Mesh {
        vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 0., 1.]],
        triangles: vec![[0, 1, 2]],
    };
    graph
        .bake_node(
            source,
            &Tree::single(Value::Mesh(Arc::new(original.clone()))),
        )
        .unwrap();
    let sheared = transform(&mut graph, source, K::Shear, &[("xz", 2.), ("yz", 3.)]);
    let scaled = transform(
        &mut graph,
        sheared,
        K::ScaleXyz,
        &[("sx", 2.), ("sy", 3.), ("sz", 4.)],
    );
    let mirrored = transform(&mut graph, scaled, K::Mirror, &[("axis", 0.), ("keep", 0.)]);
    let normals = add(&mut graph, K::MeshVertexNormals, &[]);
    graph.connect(mirrored, normals, "mesh").unwrap();
    let back_mirror = transform(
        &mut graph,
        mirrored,
        K::Mirror,
        &[("axis", 0.), ("keep", 0.)],
    );
    let back_scale = transform(
        &mut graph,
        back_mirror,
        K::ScaleXyz,
        &[("sx", 0.5), ("sy", 1. / 3.), ("sz", 0.25)],
    );
    let back = transform(
        &mut graph,
        back_scale,
        K::Shear,
        &[("xz", -2.), ("yz", -3.)],
    );
    let result = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(mesh(item(&result, sheared)).triangles, original.triangles);
    assert_eq!(mesh(item(&result, scaled)).triangles, original.triangles);
    assert_eq!(mesh(item(&result, mirrored)).triangles, vec![[0, 2, 1]]);
    let n = result.outputs[&normals].as_ref().unwrap();
    assert_eq!(n.item_count(), 3);
    let norm = 8_f64.hypot(18.);
    for value in n.branches.values().flatten() {
        near(point(value), [0., -8. / norm, 18. / norm]);
    }
    let restored = mesh(item(&result, back));
    assert_eq!(restored.triangles, original.triangles);
    for (&actual, &expected) in restored.vertices.iter().zip(&original.vertices) {
        near(actual, expected);
    }
}

fn orient(source: &Value, from: &[[f64; 3]; 3], to: &[[f64; 3]; 3]) -> Value {
    let args = [
        source.clone(),
        Value::Point(from[0]),
        Value::Point(from[1]),
        Value::Point(from[2]),
        Value::Point(to[0]),
        Value::Point(to[1]),
        Value::Point(to[2]),
    ];
    let refs: Vec<_> = args.iter().collect();
    run_item(K::OrientFrames, &refs, &|| false)
        .unwrap()
        .remove(0)
}

#[test]
fn coordinate_frame_orientation_round_trips_mesh_and_points() {
    let from = [[10., 20., 30.], [0., 2., 0.], [-3., 0., 0.]];
    let to = [[1., 2., 3.], [0., 0., 4.], [5., 0., 0.]];
    let source = Value::Point([7., 22., 34.]);
    let transformed = orient(&source, &from, &to);
    near(point(&transformed), [4., 6., 5.]);
    near(point(&orient(&transformed, &to, &from)), point(&source));

    let triangle = Mesh {
        vertices: vec![[10., 20., 30.], [10., 21., 30.], [9., 20., 30.]],
        triangles: vec![[0, 1, 2]],
    };
    let source = Value::Mesh(Arc::new(triangle.clone()));
    let transformed = orient(&source, &from, &to);
    let expected = [[1., 2., 3.], [1., 2., 4.], [2., 2., 3.]];
    for (&p, q) in mesh(&transformed).vertices.iter().zip(expected) {
        near(p, q);
    }
    let restored = orient(&transformed, &to, &from);
    assert_eq!(mesh(&restored).triangles, triangle.triangles);
    for (&p, &q) in mesh(&restored).vertices.iter().zip(&triangle.vertices) {
        near(p, q);
    }
}

#[test]
fn rotate3d_graph_uses_connected_center_and_preserves_mesh_normals() {
    let mut graph = Graph::default();
    let source = add(&mut graph, K::Box, &[]);
    let original = Mesh {
        vertices: vec![[2., 3., 4.], [3., 3., 4.], [2., 3., 5.]],
        triangles: vec![[0, 1, 2]],
    };
    graph
        .bake_node(
            source,
            &Tree::single(Value::Mesh(Arc::new(original.clone()))),
        )
        .unwrap();
    let center = add(&mut graph, K::Point, &[("x", 2.), ("y", 3.), ("z", 4.)]);
    let rotated = transform(
        &mut graph,
        source,
        K::Rotate3d,
        &[("ax", 0.), ("ay", 0.), ("az", 5.), ("angle", 90.)],
    );
    graph.connect(center, rotated, "center").unwrap();
    let back = transform(
        &mut graph,
        rotated,
        K::Rotate3d,
        &[("ax", 0.), ("ay", 0.), ("az", 5.), ("angle", -90.)],
    );
    graph.connect(center, back, "center").unwrap();
    let normals = add(&mut graph, K::MeshVertexNormals, &[]);
    graph.connect(rotated, normals, "mesh").unwrap();

    let result = Evaluator::default().evaluate(&graph, &|| false);
    let expected = [[2., 3., 4.], [2., 4., 4.], [2., 3., 5.]];
    let rotated_mesh = mesh(item(&result, rotated));
    assert_eq!(rotated_mesh.triangles, original.triangles);
    for (&p, q) in rotated_mesh.vertices.iter().zip(expected) {
        near(p, q);
    }
    let n = result.outputs[&normals].as_ref().unwrap();
    assert_eq!(n.item_count(), 3);
    for value in n.branches.values().flatten() {
        near(point(value), [1., 0., 0.]);
    }
    assert_eq!(mesh(item(&result, back)), &original);
}
