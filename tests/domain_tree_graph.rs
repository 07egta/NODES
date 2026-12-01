use nodes::engine::Evaluator;
use nodes::math_nodes::run_list;
use nodes::model::{Graph, NodeId, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn nums(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}
fn tree(rows: &[(&[u32], &[f64])]) -> Tree {
    Tree {
        branches: rows
            .iter()
            .map(|(p, values)| (p.to_vec(), nums(values)))
            .collect(),
    }
}
fn bake(graph: &mut Graph, tree: Tree) -> NodeId {
    let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
    graph.bake_node(id, &tree).unwrap();
    id
}

#[test]
fn empty_intersection_branches_are_order_independent_after_reload() {
    let a = tree(&[
        (&[0], &[10., 0.]),
        (&[1], &[]),
        (&[4, 9], &[3., 1.]),
        (&[7], &[1., 2.]),
        (&[8], &[0., 1.]),
        (&[9], &[]),
    ]);
    let b = tree(&[
        (&[0], &[]),
        (&[1], &[3., 4.]),
        (&[4, 9], &[2., 5.]),
        (&[7], &[3., 4.]),
        (&[8], &[1., 2.]),
        (&[9], &[]),
    ]);
    let expected = tree(&[
        (&[0], &[]),
        (&[1], &[]),
        (&[4, 9], &[2., 3.]),
        (&[7], &[]),
        (&[8], &[1., 1.]),
        (&[9], &[]),
    ]);
    let mut graph = Graph::default();
    let a = bake(&mut graph, a);
    let b = bake(&mut graph, b);
    let left = graph.add(NodeKind::DomainIntersection, [0.; 2]).unwrap();
    let right = graph.add(NodeKind::DomainIntersection, [0.; 2]).unwrap();
    for (target, x, y) in [(left, a, b), (right, b, a)] {
        graph.connect(x, target, "domain").unwrap();
        graph.connect(y, target, "other").unwrap();
    }
    let missing = graph.add(NodeKind::DomainIntersection, [0.; 2]).unwrap();
    graph.connect(a, missing, "domain").unwrap();
    let persisted = serde_json::to_vec(&Project::new("empty intersections", graph)).unwrap();
    let graph = decode_project(&persisted).unwrap().graph;
    let evaluation = Evaluator::default().evaluate(&graph, &|| false);
    assert_eq!(evaluation.outputs[&left], Ok(expected.clone()));
    assert_eq!(evaluation.outputs[&right], Ok(expected));
    assert!(
        evaluation.outputs[&missing]
            .as_ref()
            .unwrap_err()
            .contains("接続してください")
    );
}

#[test]
fn direct_intersection_checks_nonempty_domain_shape_and_preserves_other_modes() {
    let interval = nums(&[1., 3.]);
    let bad = nums(&[1.]);
    for ports in [[&interval[..], &[][..]], [&[][..], &interval[..]]] {
        assert_eq!(
            run_list(NodeKind::DomainIntersection, &ports, &|| false),
            Ok(vec![])
        );
    }
    for ports in [
        [&interval[..], &bad[..]],
        [&bad[..], &interval[..]],
        [&[][..], &bad[..]],
        [&bad[..], &[][..]],
    ] {
        assert!(
            run_list(NodeKind::DomainIntersection, &ports, &|| false)
                .unwrap_err()
                .contains("ちょうど 2 数値")
        );
    }
    assert!(run_list(NodeKind::DomainUnion, &[&interval, &[]], &|| false).is_err());
    assert_eq!(
        run_list(
            NodeKind::DomainUnion,
            &[&interval, &nums(&[5., 4.])],
            &|| false
        ),
        Ok(nums(&[1., 5.]))
    );
}
