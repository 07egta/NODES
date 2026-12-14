//! Session-local whole-tree barrier. The graph stores only the pass flag, never a held tree.
use crate::engine::{cancelled, checked_tree};
use crate::model::{DataType, MAX_TOTAL_WEIGHT, Node, NodeSpec, Tree, g, i};

pub(crate) const HOLD_WEIGHT_LIMIT: usize = MAX_TOTAL_WEIGHT / 2;
pub(crate) static SPEC: NodeSpec = NodeSpec {
    label: "データダム",
    category: "データ",
    description: "通す (1) は入力ツリーを渡し、止める (0) は最後に通したツリーを保持します。初回から止めた場合は空です。保持値は作品に保存しません。",
    keywords: "data dam gate hold freeze barrier データダム 停止 保持 伝播",
    inputs: &[
        g("data", "データ", DataType::Any),
        i("pass", "通す (1) / 止める (0)", 1., 0., 1.),
    ],
    output: DataType::Any,
};

/// Return the visible tree and whether a successful evaluation should commit it.
/// A closed dam does not read its data source, including upstream errors.
pub(crate) fn resolve(
    node: &Node,
    outputs: &crate::engine::Outputs,
    held: Option<&Tree>,
    cancel: &dyn Fn() -> bool,
) -> Result<(Tree, bool), String> {
    cancelled(cancel)?;
    let pass = if let Some(source) = node.inputs.get("pass") {
        let input = outputs
            .get(source)
            .and_then(|r| r.as_ref().ok())
            .ok_or("データダムの切替入力にエラーがあります。")?;
        let mut values = input.branches.values().flatten();
        let value = values
            .next()
            .ok_or("切替入力には 0 または 1 を一つ接続してください。")?;
        if values.next().is_some() {
            return Err("切替入力には 0 または 1 を一つ接続してください。".into());
        }
        value.number()?
    } else {
        node.params.get("pass").copied().unwrap_or(1.)
    };
    match pass {
        0. => Ok((held.cloned().unwrap_or_default(), false)),
        1. => {
            let source = node
                .inputs
                .get("data")
                .ok_or("データを接続してください。")?;
            let data = outputs
                .get(source)
                .and_then(|r| r.as_ref().ok())
                .ok_or("データダムの入力元にエラーがあります。")?;
            Ok((checked_tree(data.clone(), cancel)?, true))
        }
        _ => Err("データダムの切替入力は 0 または 1 にしてください。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Outputs;
    use crate::model::{Graph, NodeKind, Value};
    use std::collections::BTreeMap;

    #[test]
    fn closed_dam_retains_full_tree_even_with_upstream_error() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::DataDam, [0., 0.]).unwrap();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.connect(source, id, "data").unwrap();
        let node = graph.node_mut(id).unwrap();
        let held = Tree {
            branches: BTreeMap::from([
                (vec![0, 2], vec![Value::Number(-0.), Value::Number(5.)]),
                (vec![9], Vec::new()),
            ]),
        };
        let output = Outputs::from([(source, Ok(held.clone()))]);
        assert_eq!(
            resolve(node, &output, None, &|| false).unwrap(),
            (held.clone(), true)
        );
        node.params.insert("pass".into(), 0.);
        let error = Outputs::from([(source, Err("bad upstream".into()))]);
        assert_eq!(
            resolve(node, &error, Some(&held), &|| false).unwrap(),
            (held, false)
        );
        assert_eq!(
            resolve(node, &error, None, &|| false).unwrap(),
            (Tree::default(), false)
        );
        assert!(resolve(node, &error, None, &|| true).is_err());
    }

    #[test]
    fn gate_requires_exactly_one_binary_number() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::DataDam, [0., 0.]).unwrap();
        let gate = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.connect(gate, id, "pass").unwrap();
        let node = graph.node(id).unwrap();
        let multi = Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Number(0.), Value::Number(1.)])]),
        };
        let split = Tree {
            branches: BTreeMap::from([
                (vec![0], vec![Value::Number(0.)]),
                (vec![1], vec![Value::Number(1.)]),
            ]),
        };
        for tree in [
            multi,
            split,
            Tree::default(),
            Tree::single(Value::Number(2.)),
            Tree::single(Value::Number(f64::NAN)),
            Tree::single(Value::Number(f64::INFINITY)),
            Tree::single(Value::Point([0.; 3])),
        ] {
            let outputs = Outputs::from([(gate, Ok(tree))]);
            assert!(resolve(node, &outputs, None, &|| false).is_err());
        }
    }

    #[test]
    fn reopen_releases_latest_tree_without_mutating_previous_hold() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::DataDam, [0., 0.]).unwrap();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let gate = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        graph.connect(source, id, "data").unwrap();
        graph.connect(gate, id, "pass").unwrap();
        let node = graph.node(id).unwrap();
        let held = Tree::single(Value::Number(7.));
        let latest = Tree {
            branches: BTreeMap::from([
                (vec![4, 2], vec![Value::Number(12.)]),
                (vec![9], Vec::new()),
            ]),
        };
        let mut outputs = Outputs::from([
            (source, Ok(latest.clone())),
            (gate, Ok(Tree::single(Value::Number(0.)))),
        ]);
        assert_eq!(
            resolve(node, &outputs, Some(&held), &|| false).unwrap(),
            (held.clone(), false)
        );
        outputs.insert(gate, Ok(Tree::single(Value::Number(1.))));
        assert!(resolve(node, &outputs, Some(&held), &|| true).is_err());
        assert_eq!(
            resolve(node, &outputs, Some(&held), &|| false).unwrap(),
            (latest.clone(), true)
        );
        outputs.insert(gate, Err("bad gate".into()));
        assert!(resolve(node, &outputs, Some(&held), &|| false).is_err());
        assert_eq!(held, Tree::single(Value::Number(7.)));
        outputs.insert(gate, Ok(Tree::single(Value::Number(0.))));
        assert_eq!(
            resolve(node, &outputs, Some(&latest), &|| false).unwrap(),
            (latest, false)
        );
    }
}
