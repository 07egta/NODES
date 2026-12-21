use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project, encode_normal_copy};
use nodes::shape_history::{LineageEnd, capture, detach, fork_edit, lineage, regenerate};
use std::sync::Arc;

fn point_graph() -> (Graph, NodeId) {
    let mut graph = Graph::default();
    let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
    (graph, point)
}

fn value(graph: &Graph, id: NodeId) -> Tree {
    Evaluator::default().evaluate(graph, &|| false).outputs[&id]
        .as_ref()
        .unwrap()
        .clone()
}

fn point(x: f64) -> Tree {
    Tree::single(Value::Point([x, 0., 0.]))
}

#[test]
fn live_source_and_edited_snapshot_survive_regeneration_and_native_roundtrip() {
    let (mut graph, source) = point_graph();
    let downstream = graph.add(NodeKind::Reroute, [100., 0.]).unwrap();
    graph.connect(source, downstream, "value").unwrap();
    let before = graph.clone();
    let fixed = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    assert_eq!(&graph.nodes[..before.nodes.len()], &before.nodes);
    let edited = fork_edit(&mut graph, fixed, [300., 0.], &|| false, |tree| {
        assert_eq!(tree, &point(0.));
        Ok(point(7.))
    })
    .unwrap();
    assert_eq!(lineage(&graph, edited).chain, vec![edited, fixed, source]);
    assert_eq!(lineage(&graph, edited).end, LineageEnd::Live(source));

    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("x".into(), 11.);
    let before_refresh = graph.clone();
    let refreshed = regenerate(&mut graph, edited, [400., 0.], &|| false).unwrap();
    assert_eq!(
        &graph.nodes[..before_refresh.nodes.len()],
        &before_refresh.nodes
    );
    assert_eq!(lineage(&graph, refreshed).chain, vec![refreshed, source]);
    assert_eq!(value(&graph, source), point(11.));
    assert_eq!(value(&graph, downstream), point(11.));
    assert_eq!(value(&graph, fixed), point(0.));
    assert_eq!(value(&graph, edited), point(7.));
    assert_eq!(value(&graph, refreshed), point(11.));
    assert!(!graph.nodes.iter().any(|node| node.kind == NodeKind::Output));

    let bytes = encode_normal_copy(&Project::new("shape history", graph)).unwrap();
    let reopened = decode_project(&bytes).unwrap().graph;
    assert_eq!(
        lineage(&reopened, edited).chain,
        vec![edited, fixed, source]
    );
    assert_eq!(value(&reopened, fixed), point(0.));
    assert_eq!(value(&reopened, edited), point(7.));
    assert_eq!(value(&reopened, refreshed), point(11.));
}

#[test]
fn detach_preserves_payload_and_existing_downstream_connections() {
    let (mut graph, source) = point_graph();
    let fixed = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    let child = graph.add(NodeKind::Reroute, [300., 0.]).unwrap();
    graph.connect(fixed, child, "value").unwrap();
    let before_data = graph
        .node(fixed)
        .unwrap()
        .baked
        .as_ref()
        .unwrap()
        .data
        .clone();
    detach(&mut graph, fixed).unwrap();
    assert_eq!(
        lineage(&graph, fixed).end,
        LineageEnd::FixedWithoutSource(fixed)
    );
    assert_eq!(
        graph.node(fixed).unwrap().baked.as_ref().unwrap().data,
        before_data
    );
    assert_eq!(graph.node(child).unwrap().inputs["value"], fixed);
    let before = graph.clone();
    assert!(regenerate(&mut graph, fixed, [400., 0.], &|| false).is_err());
    assert_eq!(graph, before);
    detach(&mut graph, fixed).unwrap();
    assert_eq!(graph, before);
    assert_eq!(value(&graph, child), point(0.));
}

#[test]
fn deleted_source_never_destroys_the_fixed_result() {
    let (mut graph, source) = point_graph();
    let fixed = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    let edit = fork_edit(&mut graph, fixed, [300., 0.], &|| false, |_| Ok(point(5.))).unwrap();
    graph.remove(source);
    assert_eq!(
        lineage(&graph, edit).end,
        LineageEnd::FixedWithoutSource(fixed)
    );
    let before = graph.clone();
    assert!(regenerate(&mut graph, edit, [400., 0.], &|| false).is_err());
    assert_eq!(graph, before);
    assert_eq!(value(&graph, fixed), point(0.));
    assert_eq!(value(&graph, edit), point(5.));
    let later = fork_edit(&mut graph, edit, [500., 0.], &|| false, |_| Ok(point(9.))).unwrap();
    assert_eq!(value(&graph, later), point(9.));
}

#[test]
fn failed_edit_and_cancelled_capture_are_atomic_even_for_id_allocation() {
    let (mut graph, source) = point_graph();
    let before = graph.clone();
    assert!(capture(&mut graph, source, [200., 0.], &|| true).is_err());
    assert!(capture(&mut graph, source, [f32::NAN, 0.], &|| false).is_err());
    assert_eq!(graph, before);
    let fixed = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    let before = graph.clone();
    assert!(
        fork_edit(&mut graph, fixed, [300., 0.], &|| false, |_| {
            Err("edit failed".into())
        })
        .is_err()
    );
    assert!(
        fork_edit(&mut graph, fixed, [300., 0.], &|| false, |_| {
            Ok(point(f64::NAN))
        })
        .is_err()
    );
    assert!(
        fork_edit(&mut graph, fixed, [300., 0.], &|| false, |_| {
            Ok(Tree::default())
        })
        .is_err()
    );
    assert_eq!(graph, before);
    assert_eq!(value(&graph, fixed), point(0.));
}

#[test]
fn missing_or_disabled_or_non_geometry_source_is_rejected() {
    let (mut graph, source) = point_graph();
    let number = graph.add(NodeKind::Number, [100., 0.]).unwrap();
    graph.node_mut(source).unwrap().off = true;
    let before = graph.clone();
    for id in [source, number, 999] {
        assert!(capture(&mut graph, id, [200., 0.], &|| false).is_err());
        assert_eq!(graph, before);
    }
}

#[test]
fn malformed_or_cyclic_dormant_references_are_never_followed_for_refresh() {
    let (mut graph, source) = point_graph();
    let a = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    let b = fork_edit(&mut graph, a, [300., 0.], &|| false, |_| Ok(point(8.))).unwrap();
    graph
        .node_mut(a)
        .unwrap()
        .baked
        .as_mut()
        .unwrap()
        .inputs
        .insert("value".into(), b);
    assert_eq!(lineage(&graph, b).end, LineageEnd::Cycle(b));
    let before = graph.clone();
    assert!(regenerate(&mut graph, b, [400., 0.], &|| false).is_err());
    assert!(fork_edit(&mut graph, b, [400., 0.], &|| false, |_| Ok(point(9.))).is_err());
    assert_eq!(graph, before);
    graph
        .node_mut(a)
        .unwrap()
        .baked
        .as_mut()
        .unwrap()
        .inputs
        .insert("value".into(), 999);
    assert_eq!(lineage(&graph, b).end, LineageEnd::Missing(999));
    let before = graph.clone();
    assert!(regenerate(&mut graph, b, [400., 0.], &|| false).is_err());
    assert_eq!(graph, before);
    // Explicit detach repairs only the dormant edge, not the fixed geometry.
    detach(&mut graph, a).unwrap();
    assert_eq!(value(&graph, a), point(0.));
    assert_eq!(value(&graph, b), point(8.));
}

#[test]
fn mesh_edit_retains_tree_paths_and_does_not_change_original_mesh() {
    let mut graph = Graph::default();
    let source = graph.add(NodeKind::Box, [0., 0.]).unwrap();
    let fixed = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    let baseline = value(&graph, fixed);
    assert_eq!(baseline, value(&graph, source));
    let edited = fork_edit(&mut graph, fixed, [300., 0.], &|| false, |tree| {
        let mut result = tree.clone();
        for item in result.branches.values_mut().flatten() {
            let Value::Mesh(mesh) = item else {
                return Err("mesh expected".into());
            };
            for vertex in &mut Arc::make_mut(mesh).vertices {
                vertex[2] += 25.;
            }
        }
        result.branches.insert(vec![9, 2], Vec::new());
        Ok(result)
    })
    .unwrap();
    graph
        .node_mut(source)
        .unwrap()
        .params
        .insert("height".into(), 80.);
    let refreshed = regenerate(&mut graph, edited, [400., 0.], &|| false).unwrap();
    let output = value(&graph, edited);
    assert_eq!(value(&graph, fixed), baseline);
    assert_eq!(value(&graph, refreshed), value(&graph, source));
    assert_eq!(output.branches.get(&vec![9, 2]), Some(&Vec::new()));
    for (path, originals) in &baseline.branches {
        let updates = &output.branches[path];
        assert_eq!(originals.len(), updates.len());
        for (original, updated) in originals.iter().zip(updates) {
            let (Value::Mesh(original), Value::Mesh(updated)) = (original, updated) else {
                panic!("expected meshes");
            };
            assert_eq!(original.triangles, updated.triangles);
            assert_eq!(original.vertices.len(), updated.vertices.len());
            for (a, b) in original.vertices.iter().zip(&updated.vertices) {
                assert_eq!(*b, [a[0], a[1], a[2] + 25.]);
            }
        }
    }
}

#[test]
fn refresh_refuses_unavailable_live_source_without_losing_edits() {
    let (mut graph, source) = point_graph();
    let fixed = capture(&mut graph, source, [200., 0.], &|| false).unwrap();
    let edited = fork_edit(&mut graph, fixed, [300., 0.], &|| false, |_| Ok(point(3.))).unwrap();
    graph.node_mut(source).unwrap().off = true;
    let before = graph.clone();
    assert!(regenerate(&mut graph, edited, [400., 0.], &|| false).is_err());
    assert_eq!(graph, before);
    assert_eq!(value(&graph, edited), point(3.));
}
