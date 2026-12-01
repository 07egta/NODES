use nodes::data_tree_nodes::run_list;
use nodes::engine::Evaluator;
use nodes::model::{Graph, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};
use nodes::persistence::{Project, decode_project};

fn nums(items: &[f64]) -> Vec<Value> {
    items.iter().copied().map(Value::Number).collect()
}

fn inputs<'a>(
    kind: NodeKind,
    list: &'a [Value],
    indices: &'a [Value],
    values: &'a [Value],
    wrap: &'a [Value],
) -> Vec<&'a [Value]> {
    let mut ports = vec![list, indices, values];
    if kind == NodeKind::ReplaceItems {
        ports.push(wrap);
    }
    ports
}

#[test]
fn zero_edits_needs_no_payload_and_still_checks_budgets_and_cancel() {
    use std::cell::Cell;

    let list = nums(&[4., -0.]);
    let wrap = nums(&[0.]);
    for kind in [NodeKind::InsertItems, NodeKind::ReplaceItems] {
        let ports = inputs(kind, &list, &[], &[], &wrap);
        let unchanged = run_list(kind, &ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false).unwrap();
        assert_eq!(unchanged, list);
        assert!(unchanged[1].number().unwrap().is_sign_negative());

        let items = run_list(kind, &ports, 1, MAX_TOTAL_WEIGHT, &|| false).unwrap_err();
        assert!(items.contains("件数が上限"), "{items}");
        let weight = run_list(kind, &ports, MAX_ITEMS, 1, &|| false).unwrap_err();
        assert!(weight.contains("容量が上限"), "{weight}");

        let checks = Cell::new(0);
        let cancellation = run_list(kind, &ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| {
            checks.set(checks.get() + 1);
            checks.get() == 2
        })
        .unwrap_err();
        assert_eq!(cancellation, "計算を停止しました。");
    }
}

#[test]
fn nonempty_edits_still_require_their_payload() {
    let list = nums(&[4.]);
    let index = nums(&[0.]);
    let wrap = nums(&[0.]);
    for (kind, expected) in [
        (NodeKind::InsertItems, "挿入データがありません。"),
        (NodeKind::ReplaceItems, "置換データがありません。"),
    ] {
        let ports = inputs(kind, &list, &index, &[], &wrap);
        assert_eq!(
            run_list(kind, &ports, MAX_ITEMS, MAX_TOTAL_WEIGHT, &|| false).unwrap_err(),
            expected
        );
    }
}

#[test]
fn empty_edit_branches_survive_project_roundtrip_without_poisoning_a_valid_edit() {
    let mut graph = Graph::default();
    let branches = |a: &[f64], b: &[f64]| Tree {
        branches: [(vec![2, 4], nums(a)), (vec![9], nums(b))].into(),
    };
    let mut make = |tree| {
        let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        graph.bake_node(id, &tree).unwrap();
        id
    };
    let base = make(branches(&[4., -0.], &[15.]));
    let index = make(branches(&[], &[0.]));
    let value = make(branches(&[], &[42.]));
    let mut nodes = Vec::new();
    for kind in [NodeKind::InsertItems, NodeKind::ReplaceItems] {
        let node = graph.add(kind, [0.; 2]).unwrap();
        for (source, key) in [(base, "list"), (index, "index"), (value, "value")] {
            graph.connect(source, node, key).unwrap();
        }
        nodes.push(node);
    }
    let persisted = serde_json::to_vec(&Project::new("sparse tree edits", graph)).unwrap();
    let graph = decode_project(&persisted).unwrap().graph;
    let result = Evaluator::default().evaluate(&graph, &|| false);
    for (node, second_branch) in [(nodes[0], &[42., 15.][..]), (nodes[1], &[42.][..])] {
        let actual = result.outputs[&node].as_ref().unwrap();
        assert_eq!(*actual, branches(&[4., -0.], second_branch));
        assert!(
            actual.branches[&vec![2, 4]][1]
                .number()
                .unwrap()
                .is_sign_negative()
        );
    }
}
