//! Admission and projection for a small experimental native signed-port subset.
//! This module never evaluates a node, reads a file or clones a data tree.
use super::{Binding, MAX_BINDINGS, MAX_PORTS, NodePlan, OutputSpec, Plan};
use crate::model::NodeKind;
use crate::multi_port::{PortRef, declared_outputs, graph::PortGraph, list_item};

/// Project an immutable native snapshot into a one-shot evaluator plan.
///
/// Only demanded Number, List Item and Reroute nodes are admitted. Baked
/// Number nodes and defaulted inputs are allowed; unsupported nodes outside
/// the demand are ignored. There is no multi-source input policy yet.
/// All revisions are zero: never reuse this plan with a warm evaluator across
/// documents or metadata changes. A caller still needs supported kernels,
/// matching/default semantics, and product/UI integration.
pub fn build_signed_list_plan(
    graph: &PortGraph,
    requested: &[PortRef],
    cancelled: &dyn Fn() -> bool,
) -> Result<Plan, String> {
    if requested.is_empty() || requested.len() > MAX_PORTS {
        return Err("V3 の要求出力数が無効です。".into());
    }
    if cancelled() {
        return Err("evaluation cancelled".into());
    }
    let index = graph.connection_index();
    let mut pending = requested.to_vec();
    let mut plan = Plan::new();
    let (mut output_count, mut binding_count) = (0usize, 0usize);
    while let Some(endpoint) = pending.pop() {
        if cancelled() {
            return Err("evaluation cancelled".into());
        }
        if let Some(known) = plan.get(&endpoint.node) {
            if !known.outputs.contains_key(&endpoint.port) {
                return Err(format!("未対応の V3 出力です: {endpoint:?}"));
            }
            continue;
        }
        let node = index
            .node(endpoint.node)
            .ok_or_else(|| format!("V3 のノードがありません: {}", endpoint.node))?;
        let ports = match node.kind {
            NodeKind::Number | NodeKind::Reroute
                if node.baked.is_none() || node.kind == NodeKind::Number =>
            {
                declared_outputs(node.kind)
            }
            NodeKind::ListItem if node.baked.is_none() => list_item::layout(graph, node.id)?,
            _ => return Err(format!("未対応の V3 ノードです: {:?}", node.kind)),
        };
        if !node.off
            && node.kind == NodeKind::ListItem
            && node.params.contains_key(crate::data_tree::MATCH_PARAM)
        {
            return Err("V3 符号付き出力では明示的な枝照合設定は未対応です。".into());
        }
        if !ports.iter().any(|port| port.id == endpoint.port) {
            return Err(format!("未対応の V3 出力です: {endpoint:?}"));
        }

        let mut bindings = Vec::new();
        if !node.off && node.baked.is_none() {
            for input in node.kind.spec().inputs {
                match index
                    .incoming(node.id, input.key)
                    .map_err(|e| e.to_string())?
                {
                    [_] if node.kind == NodeKind::Number => {
                        return Err("V3 の数値は固定値・未接続の数値ノードに限ります。".into());
                    }
                    [source] => bindings.push(Binding {
                        input: input.key.into(),
                        source: *source,
                        kind: input.kind,
                    }),
                    [] if input.default.is_some() => {}
                    [] => return Err(format!("V3 の入力が未接続です: #{}:{}", node.id, input.key)),
                    _ => {
                        return Err(format!(
                            "V3 の複数入力接続は未対応です: #{}:{}",
                            node.id, input.key
                        ));
                    }
                }
            }
        }
        output_count += ports.len();
        binding_count += ports.len() * bindings.len();
        if output_count > MAX_PORTS || binding_count > MAX_BINDINGS {
            return Err("V3 の評価プランが上限を超えました。".into());
        }
        pending.extend(bindings.iter().map(|binding| binding.source));
        let outputs = ports
            .into_iter()
            .map(|output| {
                (
                    output.id,
                    OutputSpec {
                        kind: output.kind,
                        bindings: bindings.clone(),
                    },
                )
            })
            .collect();
        plan.insert(
            node.id,
            NodePlan {
                revision: 0,
                disabled: node.off,
                outputs,
            },
        );
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    #[test]
    fn signed_list_plan_uses_full_endpoints_and_rejects_reachable_fan_in() {
        let mut metadata = Graph::default();
        let source = metadata.add(NodeKind::Number, [0., 0.]).unwrap();
        let item = metadata.add(NodeKind::ListItem, [100., 0.]).unwrap();
        let sink = metadata.add(NodeKind::Reroute, [200., 0.]).unwrap();
        let other = metadata.add(NodeKind::Point, [0., 100.]).unwrap();
        let mut graph = metadata.into_port_graph().unwrap();
        list_item::resize(&mut graph, item, (0, 0), (1, 1)).unwrap();
        let signed = PortRef {
            node: item,
            port: list_item::port_id(-1).unwrap(),
        };
        let root = PortRef::primary(sink);
        graph
            .connect(PortRef::primary(source), item, "list")
            .unwrap();
        graph.connect(signed, sink, "value").unwrap();

        let plan = build_signed_list_plan(&graph, &[root], &|| false).unwrap();
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[&sink].outputs[&root.port].bindings[0].source, signed);
        let inputs = &plan[&item].outputs[&signed.port].bindings;
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].input, "list");
        assert!(!plan.contains_key(&other));
        assert!(build_signed_list_plan(&graph, &[PortRef::primary(other)], &|| false).is_err());
        assert!(build_signed_list_plan(&graph, &[root], &|| true).is_err());

        let stale = PortRef {
            node: item,
            port: list_item::port_id(-2).unwrap(),
        };
        assert!(build_signed_list_plan(&graph, &[stale], &|| false).is_err());
        graph
            .connect(PortRef::primary(other), item, "list")
            .unwrap();
        let error = build_signed_list_plan(&graph, &[root], &|| false).unwrap_err();
        assert!(error.contains("複数入力接続"));
        assert!(
            graph
                .disconnect(PortRef::primary(source), item, "list")
                .unwrap()
        );
        let error = build_signed_list_plan(&graph, &[root], &|| false).unwrap_err();
        assert!(error.contains("未対応の V3 ノード"));
    }
}
