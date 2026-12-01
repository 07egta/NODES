//! Registry and graph checks for the nodes reworked from closed PRs #50, #7 and #9.
use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeId, NodeKind as K, Tree, Value};

fn add(graph: &mut Graph, kind: K) -> NodeId {
    graph.add(kind, [0., 0.]).unwrap()
}

fn set(graph: &mut Graph, id: NodeId, key: &str, value: f64) {
    graph.node_mut(id).unwrap().params.insert(key.into(), value);
}

fn values(tree: &Tree) -> Vec<Value> {
    tree.branches.values().flatten().cloned().collect()
}

#[test]
fn ids_are_snake_case_and_registered() {
    for (kind, id) in [
        (K::PointBarycentric, "point_barycentric"),
        (K::BoxArray, "box_array"),
        (K::CurveCircleCircleXy, "curve_circle_circle_xy"),
        (K::MeshDeleteFaces, "mesh_delete_faces"),
        (K::MeshQuad, "mesh_quad"),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{id}\""));
        assert!(K::all().contains(&kind));
        assert!(!kind.spec().description.is_empty());
    }
}

#[test]
fn quad_mesh_then_vertex_normals_in_a_graph() {
    let mut graph = Graph::default();
    let corners: Vec<NodeId> = (0..4).map(|_| add(&mut graph, K::Point)).collect();
    let quad = add(&mut graph, K::MeshQuad);
    for (k, (id, xy)) in corners
        .iter()
        .zip([[0., 0.], [4., 0.], [4., 4.], [0., 4.]])
        .enumerate()
    {
        set(&mut graph, *id, "x", xy[0]);
        set(&mut graph, *id, "y", xy[1]);
        set(&mut graph, *id, "z", 0.);
        graph.connect(*id, quad, ["a", "b", "c", "d"][k]).unwrap();
    }
    let normals = add(&mut graph, K::MeshVertexNormals);
    graph.connect(quad, normals, "mesh").unwrap();
    let result = Evaluator::default().evaluate(&graph, &|| false);
    let out = values(result.outputs[&normals].as_ref().unwrap());
    assert_eq!(out.len(), 4);
    assert!(out.iter().all(|v| *v == Value::Point([0., 0., 1.])));
}

#[cfg(test)]
mod centroid_tree_graph {
    use nodes::engine::Evaluator;
    use nodes::gh_gaps2::run_list;
    use nodes::model::{Graph, NodeKind, Tree, Value};
    use nodes::persistence::{Project, decode_project};

    fn challenge() -> [Value; 3] {
        [
            Value::Point([1e9, 1e9, 0.]),
            Value::Point([-1e9, -1e9, 2.]),
            Value::Point([1e-8, -2e-8, 4.]),
        ]
    }
    fn want() -> Vec<Value> {
        vec![Value::Point([1e-8 / 3., -2e-8 / 3., 2.])]
    }

    #[test]
    fn centroid_preserves_small_coordinates_after_native_save_reload() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let target = graph.add(NodeKind::PointCentroid, [0.; 2]).unwrap();
        let points = challenge();
        graph
            .bake_node(
                source,
                &Tree {
                    branches: [
                        (vec![2, 3], points.to_vec()),
                        (vec![4], points.into_iter().rev().collect()),
                        (
                            vec![8],
                            vec![
                                Value::Point([999_999_990., 0., 1.]),
                                Value::Point([999_999_992., 0., 3.]),
                            ],
                        ),
                        (vec![9, 1], vec![]),
                    ]
                    .into(),
                },
            )
            .unwrap();
        graph.connect(source, target, "points").unwrap();
        let bytes = serde_json::to_vec(&Project::new("centroid typed paths", graph)).unwrap();
        let project = decode_project(&bytes).unwrap();
        let result = Evaluator::default().evaluate(&project.graph, &|| false);
        assert_eq!(
            result.outputs[&target],
            Ok(Tree {
                branches: [
                    (vec![2, 3], want()),
                    (vec![4], want()),
                    (vec![8], vec![Value::Point([999_999_991., 0., 2.])]),
                    (vec![9, 1], vec![]),
                ]
                .into(),
            }),
        );
    }

    #[test]
    fn direct_centroid_is_order_independent_and_cancels() {
        use std::cell::Cell;

        let mut p = challenge();
        for _ in 0..p.len() {
            assert_eq!(
                run_list(NodeKind::PointCentroid, &[&p], &|| false),
                Ok(want())
            );
            p.rotate_left(1);
        }
        let polls = Cell::new(0);
        assert!(
            run_list(NodeKind::PointCentroid, &[&p], &|| {
                polls.set(polls.get() + 1);
                polls.get() == 4
            })
            .is_err()
        );
    }
}
