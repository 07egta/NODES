//! Non-destructive shape history using the existing v1 fixed-value codec.
//!
//! A frozen Reroute is a geometry carrier, not an independent CAD object ID.
//! Its dormant "value" wire records the immediate source without making the
//! fixed result depend on it at evaluation time. An edit is a new frozen
//! carrier derived from a previous carrier; regeneration is a new capture
//! from the live ancestor, never an overwrite or an implicit edit replay.
use crate::engine::Evaluator;
use crate::model::{DataType, Graph, NodeId, NodeKind, Tree};
use std::collections::{BTreeMap, BTreeSet};

const SOURCE_PORT: &str = "value";

/// End of the immediate-source chain, from the requested node backwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineageEnd {
    Live(NodeId),
    /// The existing deletion API prunes dormant wires. Without changing the
    /// file schema we cannot distinguish explicit detach from a pruned link.
    FixedWithoutSource(NodeId),
    OtherFixed(NodeId),
    Missing(NodeId),
    Cycle(NodeId),
    Invalid(NodeId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lineage {
    /// Includes the requested node and any resolvable ancestors, once each.
    pub chain: Vec<NodeId>,
    pub end: LineageEnd,
}

/// Inspect the structural lineage without evaluating geometry. Only dormant
/// wires of frozen Reroutes are provenance edges; ordinary live input wires
/// and the saved inputs of other fixed node kinds are not history edges.
/// A frozen Reroute created outside this API can have the same representation.
pub fn lineage(graph: &Graph, id: NodeId) -> Lineage {
    let nodes: BTreeMap<_, _> = graph.nodes.iter().map(|node| (node.id, node)).collect();
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    let mut current = id;
    let end = loop {
        if !seen.insert(current) {
            break LineageEnd::Cycle(current);
        }
        let Some(node) = nodes.get(&current) else {
            break LineageEnd::Missing(current);
        };
        chain.push(current);
        let Some(baked) = &node.baked else {
            break LineageEnd::Live(current);
        };
        if node.kind != NodeKind::Reroute {
            break LineageEnd::OtherFixed(current);
        }
        if !node.inputs.is_empty() {
            break LineageEnd::Invalid(current);
        }
        if baked.inputs.is_empty() {
            break LineageEnd::FixedWithoutSource(current);
        }
        if baked.inputs.len() != 1 {
            break LineageEnd::Invalid(current);
        }
        let Some(source) = baked.inputs.get(SOURCE_PORT) else {
            break LineageEnd::Invalid(current);
        };
        current = *source;
    };
    Lineage { chain, end }
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("形状履歴の操作を中断しました。".into())
    } else {
        Ok(())
    }
}

fn geometry(tree: Tree, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let tree = crate::engine::checked_tree(tree, cancel)?;
    if tree.item_count() == 0
        || tree
            .branches
            .values()
            .flatten()
            .any(|value| !DataType::DisplayGeometry.accepts(value.kind()))
    {
        return Err("空の出力や形状以外の値は形状履歴に登録できません。".into());
    }
    Ok(tree)
}

fn fixed_geometry(
    graph: &Graph,
    id: NodeId,
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    let node = graph.node(id).ok_or("固定形状が見つかりません。")?;
    if node.kind != NodeKind::Reroute || node.off || !node.inputs.is_empty() {
        return Err("有効な固定形状を指定してください。".into());
    }
    let baked = node.baked.as_ref().ok_or("先に形状を固定してください。")?;
    geometry(crate::baked::decode_tree(&baked.data, cancel)?, cancel)
}

fn live_geometry(
    graph: &Graph,
    id: NodeId,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Tree, String> {
    let source = graph.node(id).ok_or("生成元ノードが見つかりません。")?;
    if source.off || source.baked.is_some() {
        return Err("有効なライブ生成元を指定してください。".into());
    }
    check_cancel(cancel)?;
    // Evaluate this exact graph under the exclusive operation, rather than
    // accepting a possibly stale viewport result or a reused NodeId's output.
    // This is an explicit command, not a per-frame evaluation path.
    let mut evaluation = Evaluator::default().evaluate(graph, cancel);
    if evaluation.cancelled {
        return Err("生成元の計算が中断されました。".into());
    }
    let tree = evaluation
        .outputs
        .remove(&id)
        .ok_or("生成元の計算結果がありません。")??;
    geometry(tree, cancel)
}

fn append(
    graph: &mut Graph,
    source: NodeId,
    tree: Tree,
    position: [f32; 2],
    name: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<NodeId, String> {
    check_cancel(cancel)?;
    let tree = geometry(tree, cancel)?;
    // Commit only after the existing connect, Bake budget, codec and full
    // graph validation have succeeded. On error even next_id is unchanged.
    let mut candidate = graph.clone();
    let id = candidate.add(NodeKind::Reroute, position)?;
    candidate.connect(source, id, SOURCE_PORT)?;
    candidate.bake_node(id, &tree)?;
    let node = candidate.node_mut(id).ok_or("固定形状を作成できません。")?;
    node.name = name.into();
    node.preview = true;
    candidate.validate_with_cancel(cancel)?;
    check_cancel(cancel)?;
    *graph = candidate;
    Ok(id)
}

/// Capture the complete geometry tree of a live node in a new frozen carrier.
/// The source, its upstream inputs and all existing downstream wires survive.
/// No Output node is added, so explicit export routing does not change.
pub fn capture(
    graph: &mut Graph,
    source: NodeId,
    position: [f32; 2],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<NodeId, String> {
    let tree = live_geometry(graph, source, cancel)?;
    append(graph, source, tree, position, "形状履歴: 固定", cancel)
}

/// Apply an existing geometry edit to the stored snapshot, producing a new
/// frozen child. The callback sees the actual fixed tree, not a live preview.
/// It must return the complete replacement tree, preserving any desired
/// attributes and Data Tree paths. No edit algorithm is supplied here.
pub fn fork_edit(
    graph: &mut Graph,
    snapshot: NodeId,
    position: [f32; 2],
    cancel: &(dyn Fn() -> bool + Sync),
    edit: impl FnOnce(&Tree) -> Result<Tree, String>,
) -> Result<NodeId, String> {
    check_cancel(cancel)?;
    if matches!(
        lineage(graph, snapshot).end,
        LineageEnd::Cycle(_) | LineageEnd::Invalid(_) | LineageEnd::Missing(_)
    ) {
        return Err("形状履歴の参照が壊れています。".into());
    }
    let original = fixed_geometry(graph, snapshot, cancel)?;
    check_cancel(cancel)?;
    let edited = edit(&original)?;
    append(graph, snapshot, edited, position, "形状履歴: 編集", cancel)
}

/// Re-evaluate the live ancestor and create a NEW baseline snapshot.
/// Neither the selected snapshot nor any edited descendants are replaced.
/// Refuse detached, missing, cyclic or non-live ancestry; never guess a source.
pub fn regenerate(
    graph: &mut Graph,
    snapshot: NodeId,
    position: [f32; 2],
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<NodeId, String> {
    check_cancel(cancel)?;
    fixed_geometry(graph, snapshot, cancel)?;
    let history = lineage(graph, snapshot);
    let LineageEnd::Live(source) = history.end else {
        return Err("ライブ生成元への参照がありません。固定形状は変更しません。".into());
    };
    capture(graph, source, position, cancel)
}

/// Remove the provenance link while retaining the fixed payload, ID and
/// downstream wires. In contrast to unbake, this never discards the geometry.
/// Also works when the deletion API has already pruned the source wire.
pub fn detach(graph: &mut Graph, snapshot: NodeId) -> Result<(), String> {
    fixed_geometry(graph, snapshot, &|| false)?;
    let mut candidate = graph.clone();
    let baked = candidate
        .node_mut(snapshot)
        .and_then(|node| node.baked.as_mut())
        .ok_or("固定形状が見つかりません。")?;
    baked.inputs.clear();
    candidate.validate()?;
    *graph = candidate;
    Ok(())
}
