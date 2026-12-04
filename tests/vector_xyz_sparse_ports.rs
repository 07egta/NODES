use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind, Tree, Value};
use nodes::multi_port::{PortEvaluator, PortProject, PortRef, X_PORT, Y_PORT, Z_PORT};
use nodes::persistence::{Project, encode_normal_copy, load};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn by_path(tree: &Tree) -> BTreeMap<Vec<u32>, Vec<f64>> {
    tree.branches
        .iter()
        .map(|(path, leaves)| {
            (
                path.clone(),
                leaves.iter().map(|leaf| leaf.number().unwrap()).collect(),
            )
        })
        .collect()
}

fn expected(items: [f64; 4]) -> BTreeMap<Vec<u32>, Vec<f64>> {
    BTreeMap::from([
        (vec![0], vec![items[0]]),
        (vec![2, 3], vec![items[1], items[2]]),
        (vec![5], vec![]),
        (vec![9, 1, 4], vec![items[3]]),
    ])
}

#[test]
fn sparse_vector_axes_keep_paths_and_item_order_through_both_copy_formats() {
    let dir = std::env::temp_dir().join(format!(
        "nodes-sparse-vector-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = Cleanup(dir);
    let source = dir.0.join("source.json");
    let tagged_copy = dir.0.join("tagged-copy.morph");
    let normal_copy = dir.0.join("normal-copy.morph");

    let mut graph = Graph::default();
    let vector = graph.add(NodeKind::ConstructVector, [0., 0.]).unwrap();
    let ids = [0., 180., 360.].map(|y| {
        let add = graph.add(NodeKind::Add, [800., y]).unwrap();
        graph.node_mut(add).unwrap().params.insert("b".into(), 100.);
        add
    });
    graph
        .bake_node(
            vector,
            &Tree {
                branches: BTreeMap::from([
                    (vec![0], vec![Value::Point([2., -7., 19.])]),
                    (
                        vec![2, 3],
                        vec![Value::Point([5., 17., -2.]), Value::Point([7., -11., 4.])],
                    ),
                    (vec![5], vec![]),
                    (vec![9, 1, 4], vec![Value::Point([11., 13., -5.])]),
                ]),
            },
        )
        .unwrap();

    let mut project = PortProject::from_legacy(Project::new("疎なベクトルの出力", graph)).unwrap();
    let original = project.encode().unwrap();
    std::fs::write(&source, &original).unwrap();
    let axes = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: vector, port });
    let consumers = ids.map(PortRef::primary);
    let [x, y, z] = [
        [2., 5., 7., 11.],
        [-7., 17., -11., 13.],
        [19., -2., 4., -5.],
    ];
    let mut evaluator = PortEvaluator::default();

    let mut assert_preview = |doc: &PortProject, choices: [[f64; 4]; 3]| {
        let requested = [axes, consumers].concat();
        let result = evaluator.evaluate_safe(doc, &requested, &|| false).unwrap();
        for (port, numbers) in axes.into_iter().zip([x, y, z]) {
            assert_eq!(
                by_path(result.outputs[&port].as_ref().unwrap()),
                expected(numbers)
            );
        }
        for (port, numbers) in consumers.into_iter().zip(choices) {
            assert_eq!(
                by_path(result.outputs[&port].as_ref().unwrap()),
                expected(numbers.map(|n| n + 100.))
            );
        }
    };
    for (port, to) in axes.into_iter().zip(ids) {
        project.connect(port, to, "a").unwrap();
    }
    assert_preview(&project, [x, y, z]);

    let bytes = project.encode().unwrap();
    std::fs::write(&tagged_copy, &bytes).unwrap();
    let mut reopened = PortProject::load_tagged(&tagged_copy).unwrap();
    assert_eq!(reopened.encode().unwrap(), bytes);
    assert_preview(&reopened, [x, y, z]);

    let assert_normal = |doc: &PortProject, choices: [[f64; 4]; 3], titles: [&str; 3]| {
        let plain = doc.materialize_point_ports_for_legacy_copy().unwrap();
        std::fs::write(&normal_copy, encode_normal_copy(&plain).unwrap()).unwrap();
        let fresh = load(&normal_copy).unwrap();
        let out = Evaluator::default().evaluate(&fresh.graph, &|| false);
        for ((id, numbers), title) in ids.into_iter().zip(choices).zip(titles) {
            let adapter = fresh.graph.node(id).unwrap().inputs["a"];
            let node = fresh.graph.node(adapter).unwrap();
            assert_eq!(node.kind, NodeKind::PointComponent);
            assert_eq!(node.name, title);
            assert_eq!(node.inputs["point"], vector);
            assert_eq!(
                by_path(out.outputs[&adapter].as_ref().unwrap()),
                expected(numbers)
            );
            assert_eq!(
                by_path(out.outputs[&id].as_ref().unwrap()),
                expected(numbers.map(|n| n + 100.))
            );
        }
    };
    assert_normal(&reopened, [x, y, z], ["X 成分", "Y 成分", "Z 成分"]);

    reopened
        .replace_input_wire(Some(axes[1]), Some(axes[2]), ids[1], "a")
        .unwrap();
    assert_preview(&reopened, [x, z, z]);
    assert_normal(&reopened, [x, z, z], ["X 成分", "Z 成分", "Z 成分"]);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert_eq!(std::fs::read(&tagged_copy).unwrap(), bytes);
}
