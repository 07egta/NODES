use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind};
use nodes::persistence::{self, Project};

#[test]
fn saved_modulo_returns_nearest_value_inside_advertised_half_open_interval() {
    let mut graph = Graph::default();
    let a = graph.add(NodeKind::Number, [0., 0.]).unwrap();
    let b = graph.add(NodeKind::Number, [180., 0.]).unwrap();
    let modulus = graph.add(NodeKind::Modulo, [360., 0.]).unwrap();
    graph.connect(a, modulus, "a").unwrap();
    graph.connect(b, modulus, "b").unwrap();

    let temp = std::env::temp_dir().join(format!("nodes-modulo-{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    let path = temp.join("境界.morph");
    let cases: [(f64, f64, f64); 7] = [
        (-1e-18, -1., 1.0_f64.next_down()),
        (-1e-18, 1., 1.0_f64.next_down()),
        (-1e-20, 0.5, 0.5_f64.next_down()),
        (-5.5, -2., 0.5),
        (5.5, 2., 1.5),
        (1., 1., 0.),
        (-1., 1., -0.),
    ];
    let mut failures = Vec::new();
    for (input, divisor, want) in cases {
        graph
            .node_mut(a)
            .unwrap()
            .params
            .insert("value".into(), input);
        graph
            .node_mut(b)
            .unwrap()
            .params
            .insert("value".into(), divisor);
        persistence::save(&path, &Project::new("剰余の上限", graph.clone())).unwrap();
        let loaded = persistence::load(&path).unwrap();
        let result = Evaluator::default().evaluate(&loaded.graph, &|| false);
        let actual = result.outputs[&modulus].as_ref().unwrap().branches[&vec![0]][0]
            .number()
            .unwrap();
        if !(actual >= 0. && actual < divisor.abs() && actual.to_bits() == want.to_bits()) {
            failures.push((input, divisor, actual, want));
        }
    }
    std::fs::remove_dir_all(temp).unwrap();
    assert!(failures.is_empty(), "{failures:?}");
}
