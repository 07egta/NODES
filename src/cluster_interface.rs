//! Transactional editing of the existing reusable cluster interface.
//!
//! The v1 engine addresses cluster inputs by in0..in7. A public InputId instead
//! identifies the primary inner target (including its path through nested
//! clusters). Names and display positions are not identities. Editing remaps
//! positional storage for every instance and every enclosing interface atomically.
//! Re-exposing the same inner target intentionally recreates its semantic ID;
//! removed connections are never silently reattached.
use crate::cluster::{ClusterDef, ClusterPort, MAX_CLUSTER_DEPTH, MAX_CLUSTER_INPUTS, port_default};
use crate::model::{Graph, Node, NodeId, NodeKind};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputId {
    /// Inner instance IDs from the edited definition to the terminal target.
    pub node_path: Vec<NodeId>,
    pub key: String,
}

#[derive(Clone, Debug)]
pub enum Edit {
    Rename { id: InputId, label: String },
    Move { id: InputId, index: usize },
    Remove { id: InputId },
    Expose { node: NodeId, key: String, label: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisconnectedInput {
    /// None denotes a top-level instance.
    pub containing_definition: Option<u64>,
    pub instance: NodeId,
    pub source: NodeId,
    pub input: InputId,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditReport {
    pub disconnected: Vec<DisconnectedInput>,
}

fn definition(graph: &Graph, id: u64) -> Result<&ClusterDef, String> {
    graph.clusters.iter().find(|d| d.id == id)
        .ok_or_else(|| "部品の定義が見つかりません。".into())
}

fn slot_index(key: &str) -> Result<usize, String> {
    NodeKind::Cluster.spec().inputs.iter().position(|spec| spec.key == key)
        .ok_or_else(|| format!("不明な部品の入力: {key}"))
}

fn slot_key(index: usize) -> &'static str {
    NodeKind::Cluster.spec().inputs[index].key
}

fn identity(graph: &Graph, mut def: &ClusterDef, mut port: &ClusterPort) -> Result<InputId, String> {
    let mut node_path = Vec::new();
    // The validated graph is acyclic; the bound also protects callers inspecting
    // an invalid graph that has not yet passed Graph::validate.
    for _ in 0..MAX_CLUSTER_DEPTH {
        let node = def.graph.node(port.node).ok_or("入力先のノードがありません。")?;
        node_path.push(node.id);
        if node.kind != NodeKind::Cluster {
            if !node.kind.spec().inputs.iter().any(|spec| spec.key == port.key) {
                return Err("入力先のポートがありません。".into());
            }
            return Ok(InputId { node_path, key: port.key.clone() });
        }
        def = definition(graph, node.cluster.ok_or("部品の定義がありません。")?)?;
        port = def.inputs.get(slot_index(&port.key)?)
            .ok_or("入れ子の部品の公開入力がありません。")?;
    }
    Err("部品の入力先の入れ子が深すぎます。".into())
}

/// IDs are derived from existing persisted inner node IDs and canonical keys.
/// No file migration is required, including for existing .morphpart files.
pub fn input_ids(graph: &Graph, def_id: u64) -> Result<Vec<InputId>, String> {
    let def = definition(graph, def_id)?;
    def.inputs.iter().map(|port| identity(graph, def, port)).collect()
}

fn check_label(label: &str) -> Result<(), String> {
    if label.trim().is_empty() || label.len() > 512 || label.chars().any(char::is_control) {
        return Err("入力名は空白以外の文字で 512 バイト以内にしてください。".into());
    }
    Ok(())
}

/// Apply one shared-definition edit. On failure the graph is unchanged.
/// The desktop's existing project History can restore the whole pre-edit graph,
/// including every disconnected wire and every instance parameter.
pub fn edit_inputs(graph: &mut Graph, def_id: u64, edit: Edit) -> Result<EditReport, String> {
    graph.validate()?;
    let original = definition(graph, def_id)?;
    let old_ids = input_ids(graph, def_id)?;
    let find = |id: &InputId| {
        old_ids.iter().position(|old| old == id).ok_or("公開入力が見つかりません。")
    };
    let mut updated = original.clone();
    match edit {
        Edit::Rename { id, label } => {
            check_label(&label)?;
            updated.inputs[find(&id)?].label = label;
        }
        Edit::Move { id, index } => {
            if index >= updated.inputs.len() {
                return Err("入力の移動先が範囲外です。".into());
            }
            let port = updated.inputs.remove(find(&id)?);
            updated.inputs.insert(index, port);
        }
        Edit::Remove { id } => {
            updated.inputs.remove(find(&id)?);
        }
        Edit::Expose { node, key, label } => {
            check_label(&label)?;
            if updated.inputs.len() >= MAX_CLUSTER_INPUTS {
                return Err(format!("公開入力の上限は {MAX_CLUSTER_INPUTS} 個です。"));
            }
            let target = updated.graph.node(node).ok_or("入力先のノードがありません。")?;
            let key = target.kind.canonical_input_key(&key).to_owned();
            if target.inputs.contains_key(&key) {
                return Err("内部で接続済みの入力は公開できません。".into());
            }
            if updated.inputs.iter().flat_map(ClusterPort::targets)
                .any(|(id, existing)| id == node && existing == key)
            {
                return Err("この入力はすでに公開されています。".into());
            }
            updated.inputs.push(ClusterPort {
                node, key, label, additional_targets: Vec::new(),
            });
        }
    }

    let new_ids: Vec<_> = updated.inputs.iter().map(|port| identity(graph, &updated, port))
        .collect::<Result<_, _>>()?;
    if new_ids.iter().collect::<BTreeSet<_>>().len() != new_ids.len() {
        return Err("公開入力の ID が重複しています。".into());
    }
    let mapping: Vec<_> = old_ids.iter()
        .map(|old| new_ids.iter().position(|new| new == old)).collect();
    let defaults: Vec<_> = updated.inputs.iter().map(|port| port_default(&updated, port)).collect();
    let layout_changed = old_ids != new_ids;
    let mut candidate = graph.clone();
    let mut report = EditReport::default();

    if layout_changed {
        remap_instances(&mut candidate.nodes, None, def_id, original, &old_ids, &mapping,
            &defaults, &mut report)?;
        for parent in &mut candidate.clusters {
            if parent.id == def_id {
                continue;
            }
            let instances: BTreeSet<_> = parent.graph.nodes.iter()
                .filter(|n| n.kind == NodeKind::Cluster && n.cluster == Some(def_id))
                .map(|n| n.id).collect();
            // A parent exposing a deleted child input would otherwise silently
            // change its own contract. Reject it; remove the parent exposure first.
            for port in &mut parent.inputs {
                remap_target(&instances, port.node, &mut port.key, &mapping)?;
                for target in &mut port.additional_targets {
                    remap_target(&instances, target.node, &mut target.key, &mapping)?;
                }
            }
            remap_instances(&mut parent.graph.nodes, Some(parent.id), def_id, original, &old_ids,
                &mapping, &defaults, &mut report)?;
        }
    }
    let slot = candidate.clusters.iter_mut().find(|d| d.id == def_id)
        .ok_or("部品の定義がありません。")?;
    *slot = updated;
    candidate.validate()?;
    // Verify the logical IDs survive the physical slot remapping.
    for def in &candidate.clusters {
        let ids = input_ids(&candidate, def.id)?;
        if def.id == def_id {
            if ids != new_ids {
                return Err("公開入力の ID が変わりました。".into());
            }
        } else if ids != input_ids(graph, def.id)? {
            return Err("親部品の公開入力 ID が変わりました。".into());
        }
    }
    *graph = candidate;
    Ok(report)
}

fn remap_target(instances: &BTreeSet<NodeId>, node: NodeId, key: &mut String,
    mapping: &[Option<usize>]) -> Result<(), String> {
    if instances.contains(&node) {
        let index = slot_index(key)?;
        let new = mapping.get(index).copied().flatten()
            .ok_or("親部品で公開中の入力です。先に親部品の公開を解除してください。")?;
        *key = slot_key(new).into();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn remap_instances(
    nodes: &mut [Node], containing_definition: Option<u64>, def_id: u64,
    original: &ClusterDef, old_ids: &[InputId], mapping: &[Option<usize>],
    defaults: &[Option<f64>], report: &mut EditReport,
) -> Result<(), String> {
    for node in nodes.iter_mut().filter(|n| n.kind == NodeKind::Cluster && n.cluster == Some(def_id)) {
        for (key, source) in std::mem::take(&mut node.inputs) {
            let index = slot_index(&key)?;
            let new = mapping.get(index).ok_or("非公開入力に接続があります。先に解除してください。")?;
            if let Some(new) = new {
                node.inputs.insert(slot_key(*new).into(), source);
            } else {
                report.disconnected.push(DisconnectedInput {
                    containing_definition, instance: node.id, source,
                    input: old_ids[index].clone(), label: original.inputs[index].label.clone(),
                });
            }
        }
        // Inactive slots contain legacy placeholder defaults. Never let a
        // newly exposed input accidentally inherit the previous occupant's value.
        let old_params = std::mem::take(&mut node.params);
        for (old, new) in mapping.iter().enumerate() {
            if let Some(new) = new
                && let Some(value) = old_params.get(slot_key(old))
            {
                node.params.insert(slot_key(*new).into(), *value);
            }
        }
        for (index, default) in defaults.iter().enumerate() {
            if !mapping.contains(&Some(index)) && let Some(value) = default {
                node.params.insert(slot_key(index).into(), *value);
            }
        }
    }
    Ok(())
}

/// Detect the variables the current bounded expression parser actually uses.
/// Constants and function names never create ports. The stable x/y/z/w keys
/// are returned in declared input order, independent of expression traversal.
pub fn expression_inputs(source: &str) -> Result<Vec<&'static str>, String> {
    use crate::expr::Expr;
    fn visit(expr: &Expr, used: &mut [bool; 4]) {
        match expr {
            Expr::Var(index) => {
                if let Some(value) = used.get_mut(*index) {
                    *value = true;
                }
            }
            Expr::Neg(inner) => visit(inner, used),
            Expr::Bin(_, left, right) => {
                visit(left, used);
                visit(right, used);
            }
            Expr::Call(_, args) => {
                for arg in args {
                    visit(arg, used);
                }
            }
            Expr::Num(_) => {}
        }
    }
    let expr = crate::expr::parse(source)?;
    let mut used = [false; 4];
    visit(&expr, &mut used);
    Ok(["x", "y", "z", "w"].into_iter().zip(used)
        .filter_map(|(key, present)| present.then_some(key)).collect())
}
