//! Transactional reuse of existing cluster definitions without changing .morph
//! or .morphpart schemas. All evaluation still uses the ordinary Cluster node.
use crate::cluster::{self, ClusterDef};
use crate::model::{Graph, Node, NodeId, NodeKind};
use std::collections::BTreeMap;

/// A stable slot key and its saved public name and effective numeric default.
/// A missing default means a connection is required by the public contract.
#[derive(Clone, Debug, PartialEq)]
pub struct PublicInput {
    pub key: String,
    pub label: String,
    pub default: Option<f64>,
}

fn definition(graph: &Graph, id: u64) -> Result<&ClusterDef, String> {
    graph
        .clusters
        .iter()
        .find(|def| def.id == id)
        .ok_or_else(|| format!("部品の定義 ID {id} が見つかりません。"))
}

fn instance(graph: &Graph, id: NodeId) -> Result<&Node, String> {
    let node = graph.node(id).ok_or("部品の配置が見つかりません。")?;
    if node.kind != NodeKind::Cluster {
        return Err("まとめノードを指定してください。".into());
    }
    Ok(node)
}

fn slot_index(key: &str) -> Result<usize, String> {
    let index = key
        .strip_prefix("in")
        .and_then(|suffix| suffix.parse::<usize>().ok())
        .ok_or("公開入力のキーが無効です。")?;
    if key != format!("in{index}") {
        return Err("公開入力のキーが無効です。".into());
    }
    Ok(index)
}

/// Describe public inputs in their saved slot order. Unlike the static Cluster
/// NodeSpec, this uses the shared recursive resolver to distinguish numeric
/// defaults from required inputs, including nested definitions and shared
/// inputs with incompatible defaults.
pub fn public_inputs(graph: &Graph, def_id: u64) -> Result<Vec<PublicInput>, String> {
    graph.validate()?;
    let def = definition(graph, def_id)?;
    Ok(def
        .inputs
        .iter()
        .enumerate()
        .map(|(index, port)| PublicInput {
            key: format!("in{index}"),
            label: port.label.clone(),
            default: cluster::port_default_at(&graph.clusters, def, index),
        })
        .collect())
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.len() > 512 || name.contains('\0') {
        return Err("名前が空か長すぎるか、使えない文字があります。".into());
    }
    Ok(())
}

/// Change the saved public name without changing slot identity or its targets.
/// Existing desktop live labels are intentionally unchanged by this API.
pub fn rename_public_input(
    graph: &mut Graph,
    def_id: u64,
    key: &str,
    name: &str,
) -> Result<(), String> {
    validate_name(name)?;
    let index = slot_index(key)?;
    public_inputs(graph, def_id)?;
    let mut next = graph.clone();
    let port = next
        .clusters
        .iter_mut()
        .find(|def| def.id == def_id)
        .and_then(|def| def.inputs.get_mut(index))
        .ok_or("公開入力が見つかりません。")?;
    port.label = name.trim().to_owned();
    next.validate()?;
    *graph = next;
    Ok(())
}

/// Set the default of every numeric target of a saved public slot.
/// A required geometry input cannot be converted into a numeric input.
/// Explicit overrides already stored on placed instances are not changed.
pub fn set_numeric_default(
    graph: &mut Graph,
    def_id: u64,
    key: &str,
    value: f64,
) -> Result<(), String> {
    if !value.is_finite() {
        return Err("既定値には有限の数値を指定してください。".into());
    }
    graph.validate()?;
    let index = slot_index(key)?;
    let def = definition(graph, def_id)?;
    let port = def.inputs.get(index).ok_or("公開入力が見つかりません。")?;
    let targets: Vec<_> = port
        .targets()
        .map(|(id, key)| (id, key.to_owned()))
        .collect();
    for (id, key) in &targets {
        if cluster::target_default(&graph.clusters, def, *id, key).is_none() {
            return Err("接続が必要な入力に数値の既定値を設定できません。".into());
        }
    }

    let mut next = graph.clone();
    let def = next
        .clusters
        .iter_mut()
        .find(|def| def.id == def_id)
        .ok_or("部品の定義が見つかりません。")?;
    for (id, key) in targets {
        def.graph
            .node_mut(id)
            .ok_or("部品の内部ノードがありません。")?
            .params
            .insert(key, value);
    }
    next.validate()?;
    *graph = next;
    Ok(())
}

/// Place a definition with named slot keys and all required connections.
/// No node is added when a key, source, position or required input is invalid.
pub fn instantiate_bound(
    graph: &mut Graph,
    def_id: u64,
    position: [f32; 2],
    bindings: &BTreeMap<String, NodeId>,
) -> Result<NodeId, String> {
    let inputs = public_inputs(graph, def_id)?;
    for key in bindings.keys() {
        if !inputs.iter().any(|port| &port.key == key) {
            return Err(format!("公開入力「{key}」が見つかりません。"));
        }
    }
    for port in &inputs {
        if port.default.is_none() && !bindings.contains_key(&port.key) {
            return Err(format!("「{}」を接続してください。", port.label));
        }
    }

    let mut next = graph.clone();
    let id = cluster::instantiate(&mut next, def_id, position)?;
    for port in inputs {
        if let Some(source) = bindings.get(&port.key) {
            next.connect(*source, id, &port.key)?;
        } else if let Some(value) = port.default {
            next.node_mut(id)
                .ok_or("部品の配置が見つかりません。")?
                .params
                .insert(port.key, value);
        }
    }
    next.validate()?;
    *graph = next;
    Ok(id)
}

/// Duplicate one instance, preserving its settings, incoming wires, and baked
/// value (if any). Both nodes refer to the same definition; no consumers move.
pub fn duplicate_instance(
    graph: &mut Graph,
    id: NodeId,
    position: [f32; 2],
) -> Result<NodeId, String> {
    graph.validate()?;
    let mut original = instance(graph, id)?.clone();
    let mut next = graph.clone();
    let new_id = next.add(NodeKind::Cluster, position)?;
    original.id = new_id;
    original.position = position;
    *next
        .node_mut(new_id)
        .ok_or("部品の配置が見つかりません。")? = original;
    next.validate()?;
    *graph = next;
    Ok(new_id)
}

/// Create an independent revision (a new root and independent nested
/// definitions) using the validated, bounded .morphpart export/import path.
/// The revision label and new definition ID persist in existing file formats;
/// this is explicit snapshot versioning, not a global version registry.
pub fn fork_revision(
    graph: &mut Graph,
    def_id: u64,
    name: &str,
    revision: u32,
) -> Result<u64, String> {
    validate_name(name)?;
    if revision == 0 {
        return Err("改訂番号は 1 以上を指定してください。".into());
    }
    let label = format!("{} v{revision}", name.trim());
    validate_name(&label)?;
    public_inputs(graph, def_id)?;
    let part = cluster::export_part(graph, def_id)?;
    let mut next = graph.clone();
    let root = cluster::import_part(&mut next, part.as_bytes())?;
    next.clusters
        .iter_mut()
        .find(|def| def.id == root)
        .ok_or("部品の定義が見つかりません。")?
        .name = label;
    next.validate()?;
    *graph = next;
    Ok(root)
}

/// Explicitly move an unbaked instance to a compatible revision. Slot order,
/// target identities and required/default status must agree. A label or numeric
/// default may change; the instance's own values and wires are preserved.
pub fn retarget_instance(graph: &mut Graph, id: NodeId, new_def: u64) -> Result<(), String> {
    let node = instance(graph, id)?;
    if node.baked.is_some() {
        return Err("固定中の部品は改訂できません。先に固定を解除してください。".into());
    }
    let old_def = node.cluster.ok_or("部品の定義がありません。")?;
    let old_inputs = public_inputs(graph, old_def)?;
    let new_inputs = public_inputs(graph, new_def)?;
    let old = definition(graph, old_def)?;
    let new = definition(graph, new_def)?;
    if old.output != new.output
        || old.inputs.len() != new.inputs.len()
        || !old
            .inputs
            .iter()
            .zip(&new.inputs)
            .all(|(a, b)| a.targets().eq(b.targets()))
        || !old_inputs
            .iter()
            .zip(&new_inputs)
            .all(|(a, b)| a.default.is_some() == b.default.is_some())
    {
        return Err("公開入力または出力の契約が異なるため、改訂できません。".into());
    }
    let new_name = (node.name == old.name).then(|| new.name.clone());
    let mut next = graph.clone();
    let node = next.node_mut(id).ok_or("部品の配置が見つかりません。")?;
    node.cluster = Some(new_def);
    if let Some(name) = new_name {
        node.name = name;
    }
    next.validate()?;
    *graph = next;
    Ok(())
}
