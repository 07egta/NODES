//! Geometry transfer regressions through existing graph and node boundaries.
use nodes::engine::{Evaluation, Evaluator};
use nodes::gh_extra;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

fn tree(ev: &Evaluation, id: NodeId) -> &Tree {
    ev.outputs[&id].as_ref().unwrap()
}

fn mesh(value: &Value) -> &Arc<Mesh> {
    match value {
        Value::Mesh(mesh) => mesh,
        _ => panic!("mesh expected"),
    }
}

fn first(ev: &Evaluation, id: NodeId) -> &Arc<Mesh> {
    mesh(tree(ev, id).branches.values().next().unwrap().first().unwrap())
}

fn add(graph: &mut Graph, kind: NodeKind) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn connect(graph: &mut Graph, from: NodeId, to: NodeId) {
    graph.connect(from, to, "geometry").unwrap();
}

#[test]
fn singleton_merge_shares_upstream_and_fanout_without_mutation() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Sphere);
    let a = add(&mut graph, NodeKind::Merge);
    let b = add(&mut graph, NodeKind::Merge);
    let moved = add(&mut graph, NodeKind::Move);
    connect(&mut graph, source, a);
    connect(&mut graph, source, b);
    connect(&mut graph, a, moved);
    graph
        .node_mut(moved)
        .unwrap()
        .params
        .insert("x".into(), 12.);
    let mut evaluator = Evaluator::default();
    let initial = evaluator.evaluate(&graph, &|| false);
    assert!(!initial.cancelled);
    let original = first(&initial, source);
    assert!(Arc::ptr_eq(original, first(&initial, a)));
    assert!(Arc::ptr_eq(original, first(&initial, b)));
    let moved_mesh = first(&initial, moved);
    assert!(!Arc::ptr_eq(original, moved_mesh));
    assert_eq!(original.triangles, moved_mesh.triangles);
    for (p, q) in original.vertices.iter().zip(&moved_mesh.vertices) {
        assert_eq!([p[0] + 12., p[1], p[2]], *q);
    }
    let warm = evaluator.evaluate(&graph, &|| false);
    assert!(Arc::ptr_eq(original, first(&warm, a)));
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("radius".into(), 30.);
    let changed = evaluator.evaluate(&graph, &|| false);
    assert!(!Arc::ptr_eq(original, first(&changed, source)));
    assert!(Arc::ptr_eq(first(&changed, source), first(&changed, a)));
    assert!(Arc::ptr_eq(first(&changed, a), first(&changed, b)));
    assert_eq!(
        changed.outputs,
        Evaluator::default().evaluate(&graph, &|| false).outputs
    );
    // A retained previous evaluation is still readable after the source edit.
    assert_eq!(original.vertices[0], [0., 0., 25.]);
}

#[test]
fn multi_merge_preserves_part_order_and_offsets() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Box);
    let array = add(&mut graph, NodeKind::LinearArray);
    let merged = add(&mut graph, NodeKind::Merge);
    graph
        .node_mut(array)
        .unwrap()
        .params
        .insert("count".into(), 3.);
    connect(&mut graph, source, array);
    connect(&mut graph, array, merged);
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    let parts = tree(&ev, array).branches.values().next().unwrap();
    assert_eq!(parts.len(), 3);
    let mut expected = Mesh::default();
    for part in parts {
        let part = mesh(part);
        let offset = expected.vertices.len() as u32;
        expected.vertices.extend_from_slice(&part.vertices);
        expected.triangles.extend(
            part.triangles
                .iter()
                .map(|t| t.map(|i| i + offset)),
        );
        assert!(!Arc::ptr_eq(part, first(&ev, merged)));
    }
    assert_eq!(first(&ev, merged).as_ref(), &expected);
}

fn triangle() -> Arc<Mesh> {
    Arc::new(Mesh {
        vertices: vec![[-0., 0., 0.], [2., 0., 0.], [0., 3., 0.]],
        triangles: vec![[0, 1, 2]],
    })
}

#[test]
fn singleton_merge_preserves_sparse_paths_and_empty_branches() {
    let mut graph = Graph::default();
    let source = add(&mut graph, NodeKind::Box);
    let merged = add(&mut graph, NodeKind::Merge);
    let input = Tree {
        branches: BTreeMap::from([
            (vec![3, 5], vec![Value::Mesh(triangle())]),
            (vec![7], Vec::new()),
            (vec![9], vec![Value::Mesh(triangle())]),
        ]),
    };
    graph.bake_node(source, &input).unwrap();
    connect(&mut graph, source, merged);
    let ev = Evaluator::default().evaluate(&graph, &|| false);
    let before = tree(&ev, source);
    let after = tree(&ev, merged);
    assert_eq!(before, after);
    for (path, items) in &before.branches {
        if let [item] = items.as_slice() {
            assert!(Arc::ptr_eq(mesh(item), mesh(&after.branches[path][0])));
        } else {
            assert!(after.branches[path].is_empty());
        }
    }
}

#[test]
fn camera_winding_and_coordinates_preserve_immutable_input() {
    let original = triangle();
    let sibling = Arc::clone(&original);
    let before = original.as_ref().clone();
    let source = Value::Mesh(original);
    let center = Value::Point([1., 2., 3.]);
    for factor in [2., -2.] {
        let scale = Value::Number(factor);
        let output =
            gh_extra::run_item(NodeKind::CameraObscura, &[&source, &center, &scale], &|| {
                false
            })
            .unwrap();
        let mapped = mesh(&output[0]);
        assert!(!Arc::ptr_eq(mapped, &sibling));
        for (p, q) in before.vertices.iter().zip(&mapped.vertices) {
            let c = [1., 2., 3.];
            let expected: [f64; 3] =
                std::array::from_fn(|i| c[i] - (p[i] - c[i]) * factor);
            assert_eq!(q.map(f64::to_bits), expected.map(f64::to_bits));
        }
        let winding = if factor > 0. { [0, 2, 1] } else { [0, 1, 2] };
        assert_eq!(mapped.triangles, vec![winding]);
        assert_eq!(sibling.as_ref(), &before);
    }
    let factor = Value::Number(2.);
    assert!(
        gh_extra::run_item(NodeKind::CameraObscura, &[&source, &center, &factor], &|| {
            true
        })
        .is_err()
    );
    assert_eq!(sibling.as_ref(), &before);
}
