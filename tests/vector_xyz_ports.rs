use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind};
use nodes::multi_port::{PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::{Project, decode_project};

fn numbers(g: &Graph, ids: [u64; 4]) -> [f64; 4] {
    let out = Evaluator::default().evaluate(g, &|| false);
    ids.map(|id| {
        out.outputs[&id]
            .as_ref()
            .unwrap()
            .branches
            .values()
            .flatten()
            .next()
            .unwrap()
            .number()
            .unwrap()
    })
}

#[test]
fn vector_axes_survive_tagged_reopen_and_ordinary_copy_without_merging() {
    let mut graph = Graph::default();
    let vector = graph.add(NodeKind::ConstructVector, [0., 300.]).unwrap();
    let point = graph.add(NodeKind::Point, [0., 600.]).unwrap();
    let add = |g: &mut Graph, row: usize| g.add(NodeKind::Add, [820., row as f32 * 150.]).unwrap();
    let ids = [
        add(&mut graph, 0),
        add(&mut graph, 1),
        add(&mut graph, 2),
        add(&mut graph, 3),
    ];
    for (node, xyz) in [(vector, [2., -7., 19.]), (point, [29., 37., 41.])] {
        for (axis, v) in ["x", "y", "z"].into_iter().zip(xyz) {
            graph.node_mut(node).unwrap().params.insert(axis.into(), v);
        }
    }
    for id in ids {
        graph.node_mut(id).unwrap().params.insert("b".into(), 100.);
    }
    let mut project = PortProject::from_legacy(Project::new("点とベクトルの出力", graph)).unwrap();
    for (id, (node, port)) in ids.into_iter().zip([
        (vector, X_PORT),
        (vector, Y_PORT),
        (vector, Z_PORT),
        (point, Y_PORT),
    ]) {
        project.connect(PortRef { node, port }, id, "a").unwrap();
    }
    let tagged = project.encode().unwrap();
    let reopened = PortProject::decode(&tagged).unwrap();
    let ordinary = reopened.materialize_point_ports_for_legacy_copy().unwrap();
    let fresh = decode_project(&serde_json::to_vec(&ordinary).unwrap()).unwrap();
    assert_eq!(numbers(&fresh.graph, ids), [102., 93., 119., 137.]);
    assert_eq!(reopened.encode().unwrap(), tagged);
    for (id, expected) in ids
        .into_iter()
        .zip(["X 成分", "Y 成分", "Z 成分", "Y 座標"])
    {
        let route = fresh.graph.node(id).unwrap().inputs["a"];
        assert_eq!(fresh.graph.node(route).unwrap().name, expected);
    }
}
