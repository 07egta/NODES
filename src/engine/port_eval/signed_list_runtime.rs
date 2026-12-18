//! Opt-in library evaluator for the bounded native signed-list subset.
//! No file I/O, editor integration, or persisted/warm evaluator state.
use super::{
    Kernel, NativePortEvaluator, PortEvaluation, Request, native_plan::build_signed_list_plan,
};
use crate::engine::{cancelled, checked_tree, prepare_input_tree};
use crate::model::{Node, NodeId, NodeKind, Tree, Value};
use crate::multi_port::{PortId, PortRef, graph::PortGraph, list_item};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Evaluate the same restricted snapshot accepted by the signed-list planner.
/// This deliberately does not expose a persistent cache or an ordinary editor
/// entry point. Explicit match-mode overrides and fan-in are unsupported.
pub fn evaluate_signed_list_snapshot(
    graph: &PortGraph,
    requested: &[PortRef],
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<PortEvaluation, String> {
    let plan = build_signed_list_plan(graph, requested, stop)?;
    NativePortEvaluator::default().evaluate(
        &plan,
        requested,
        &SignedListKernel {
            graph,
            by_id: graph
                .metadata()
                .nodes
                .iter()
                .map(|node| (node.id, node))
                .collect(),
        },
        stop,
    )
}

struct SignedListKernel<'a> {
    graph: &'a PortGraph,
    by_id: BTreeMap<NodeId, &'a Node>,
}

fn inputs<'a>(
    node: &Node,
    request: &'a Request,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Cow<'a, Tree>>, String> {
    node.kind
        .spec()
        .inputs
        .iter()
        .map(|spec| {
            cancelled(stop)?;
            let source = request.inputs.iter().find(|input| input.input == spec.key);
            let tree = if let Some(input) = source {
                Cow::Borrowed(input.tree.as_ref())
            } else if let Some(default) = spec.default {
                Cow::Owned(Tree::single(Value::Number(
                    *node.params.get(spec.key).unwrap_or(&default),
                )))
            } else {
                return Err(format!("「{}」を接続してください。", spec.label));
            };
            prepare_input_tree(node, spec, tree, stop)
        })
        .collect()
}

impl Kernel for SignedListKernel<'_> {
    fn run(
        &self,
        id: NodeId,
        requests: &[&Request],
        stop: &(dyn Fn() -> bool + Sync),
    ) -> BTreeMap<PortId, Result<Tree, String>> {
        let fail = |error: String| {
            requests
                .iter()
                .map(|request| (request.port, Err(error.clone())))
                .collect()
        };
        let Some(request) = requests.first() else {
            return BTreeMap::new();
        };
        let Some(&node) = self.by_id.get(&id) else {
            return fail(format!("V3 のノードがありません: {id}"));
        };
        let same_bindings = |other: &Request| {
            other.inputs.len() == request.inputs.len()
                && other
                    .inputs
                    .iter()
                    .zip(&request.inputs)
                    .all(|(a, b)| a.input == b.input && a.source == b.source)
        };
        if requests.iter().any(|other| !same_bindings(other)) {
            return fail("V3 の複数出力で入力順が一致しません。".into());
        }
        let run = || -> Result<BTreeMap<PortId, Result<Tree, String>>, String> {
            if node.kind == NodeKind::Number {
                // Only unconnected or baked Numbers are admitted by the plan.
                // Keep all of their legacy numeric, branching and validation behavior.
                let value =
                    crate::engine::evaluate_node(node, &crate::engine::Outputs::new(), stop)?;
                return Ok(BTreeMap::from([(request.port, Ok(value))]));
            }
            let mut input = inputs(node, request, stop)?;
            match node.kind {
                NodeKind::ListItem => {
                    let demanded: BTreeSet<_> =
                        requests.iter().map(|request| request.port).collect();
                    let matched = crate::data_tree::legacy_branch_matches(&input);
                    Ok(list_item::solve_requested_matched(
                        self.graph, id, &demanded, matched, stop,
                    )?
                    .into_iter()
                    .map(|(endpoint, tree)| (endpoint.port, tree))
                    .collect())
                }
                NodeKind::Reroute => {
                    // Match legacy whole-tree Reroute and retain explicit empty branches.
                    let tree = input.pop().ok_or("V3 の入力値がありません。")?.into_owned();
                    Ok(BTreeMap::from([(request.port, checked_tree(tree, stop))]))
                }
                _ => Err("未対応の V3 ノードです。".into()),
            }
        };
        run().unwrap_or_else(fail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    #[test]
    fn disabled_and_baked_nodes_do_not_demand_dormant_upstream_paths() {
        let mut legacy = Graph::default();
        let unsupported = legacy.add(NodeKind::Add, [0., 0.]).unwrap();
        let disabled = legacy.add(NodeKind::Reroute, [100., 0.]).unwrap();
        let baked = legacy.add(NodeKind::Number, [100., 100.]).unwrap();
        legacy.connect(unsupported, disabled, "value").unwrap();
        legacy.node_mut(disabled).unwrap().off = true;
        legacy.connect(unsupported, baked, "value").unwrap();
        let stored = Tree::single(Value::Number(17.));
        legacy.bake_node(baked, &stored).unwrap();
        assert_eq!(
            legacy
                .node(baked)
                .unwrap()
                .baked
                .as_ref()
                .unwrap()
                .inputs
                .get("value"),
            Some(&unsupported)
        );
        let graph = legacy.into_port_graph().unwrap();
        let disabled = PortRef::primary(disabled);
        let baked = PortRef::primary(baked);
        let unsupported = PortRef::primary(unsupported);
        let plan = build_signed_list_plan(&graph, &[disabled, baked], &|| false).unwrap();
        assert!(plan[&disabled.node].disabled);
        assert!(
            plan[&disabled.node].outputs[&disabled.port]
                .bindings
                .is_empty()
        );
        assert!(plan[&baked.node].outputs[&baked.port].bindings.is_empty());
        assert!(!plan.contains_key(&unsupported.node));
        let result = evaluate_signed_list_snapshot(&graph, &[disabled, baked], &|| false).unwrap();
        assert_eq!(result.computed_nodes, 1);
        assert_eq!(
            result.outputs[&disabled].as_ref().unwrap().as_ref(),
            &Tree::default()
        );
        assert_eq!(result.outputs[&baked].as_ref().unwrap().as_ref(), &stored);
        assert!(!result.outputs.contains_key(&unsupported));
        assert!(evaluate_signed_list_snapshot(&graph, &[unsupported], &|| false).is_err());
    }
}
