use nodes::engine::Evaluator;
use nodes::model::{Graph, Mesh, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};
use std::sync::Arc;

fn grid(offset: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: [[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]]
            .map(|[x, y, z]| [x + offset, y, z])
            .to_vec(),
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }))
}

fn after_edit(offset: f64) -> Value {
    Value::Mesh(Arc::new(Mesh {
        vertices: vec![[offset, 0., 0.], [offset + 1., 1., 0.], [offset, 1., 0.]],
        triangles: vec![[0, 1, 2]],
    }))
}

fn baked(graph: &mut Graph, kind: NodeKind, value: Tree) -> NodeId {
    let id = graph.add(kind, [0.; 2]).unwrap();
    graph.bake_node(id, &value).unwrap();
    id
}
fn ones(items: &[f64]) -> Tree {
    Tree {
        branches: [(vec![0], items.iter().copied().map(Value::Number).collect())].into(),
    }
}
fn reopen(graph: Graph) -> Graph {
    let bytes = serde_json::to_vec(&Project::new("mesh editing lists", graph)).unwrap();
    decode_project(&bytes).unwrap().graph
}

#[test]
fn saved_mesh_edits_keep_every_mesh_and_branch_order() {
    let mut graph = Graph::default();
    let list = baked(
        &mut graph,
        NodeKind::Box,
        Tree {
            branches: [
                (vec![2, 3], vec![grid(0.), grid(10.)]),
                (vec![8], vec![grid(20.)]),
            ]
            .into(),
        },
    );
    let mut nodes = Vec::new();
    for (kind, key, data) in [
        (NodeKind::MeshDeleteFaces, "indices", &[0.][..]),
        (NodeKind::MeshDeleteVertices, "indices", &[1.][..]),
        (NodeKind::MeshCullFaces, "pattern", &[1., 0.][..]),
        (NodeKind::MeshCullVertices, "pattern", &[0., 1., 0., 0.][..]),
    ] {
        let selection = baked(&mut graph, NodeKind::Number, ones(data));
        let edit = graph.add(kind, [0.; 2]).unwrap();
        graph.connect(list, edit, "mesh").unwrap();
        graph.connect(selection, edit, key).unwrap();
        nodes.push((kind, edit));
    }
    let result = Evaluator::default().evaluate(&reopen(graph), &|| false);
    let expected = Tree {
        branches: [
            (vec![2, 3], vec![after_edit(0.), after_edit(10.)]),
            (vec![8], vec![after_edit(20.)]),
        ]
        .into(),
    };
    for (kind, edit) in nodes {
        assert_eq!(result.outputs[&edit], Ok(expected.clone()), "{kind:?}");
    }
}

#[test]
fn linked_empty_mesh_branch_is_preserved_but_missing_mesh_wire_is_an_error() {
    let mut graph = Graph::default();
    let list = baked(
        &mut graph,
        NodeKind::Box,
        Tree {
            branches: [(vec![1], vec![grid(10.)]), (vec![9, 2], vec![])].into(),
        },
    );
    let index = baked(&mut graph, NodeKind::Number, ones(&[0.]));
    let present = graph.add(NodeKind::MeshDeleteFaces, [0.; 2]).unwrap();
    let missing = graph.add(NodeKind::MeshDeleteFaces, [0.; 2]).unwrap();
    for id in [present, missing] {
        graph.connect(index, id, "indices").unwrap();
    }
    graph.connect(list, present, "mesh").unwrap();
    let result = Evaluator::default().evaluate(&reopen(graph), &|| false);
    assert_eq!(
        result.outputs[&present],
        Ok(Tree {
            branches: [(vec![1], vec![after_edit(10.)]), (vec![9, 2], vec![])].into(),
        })
    );
    assert!(
        result.outputs[&missing]
            .as_ref()
            .unwrap_err()
            .contains("接続してください")
    );
}

#[test]
fn later_mesh_selection_and_repeated_selection_work_are_bounded() {
    use nodes::gh_extra::run_list;

    let pair = [grid(0.), after_edit(10.)];
    let too_big_for_second = [Value::Number(1.)];
    let result = run_list(
        NodeKind::MeshDeleteFaces,
        &[&pair, &too_big_for_second],
        &|| false,
    );
    assert!(result.unwrap_err().contains("範囲外"));

    let many = vec![grid(0.); 4_000];
    let repeated_selection = vec![Value::Number(0.); 1_000];
    let result = run_list(
        NodeKind::MeshDeleteFaces,
        &[&many, &repeated_selection],
        &|| false,
    );
    assert!(result.unwrap_err().contains("組み合わせ"));
}
