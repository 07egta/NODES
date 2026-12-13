//! Node fragments independent of document storage and OS clipboard text.
//!
//! Normal and tagged projects share node/group remapping. Only a duplicate
//! made directly from the destination may retain incoming graph wires.
use crate::{
    annotations::{Group, MAX_GROUPS},
    cluster::ClusterDef,
    model::{Graph, MAX_NODES, Node, NodeId},
    multi_port::{PortProject, PortRef, Wire},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct GraphClipboard {
    nodes: Vec<Node>,
    groups: Vec<Group>,
    definitions: Vec<ClusterDef>,
}

impl GraphClipboard {
    pub fn capture(graph: &Graph, selected: &BTreeSet<NodeId>) -> Result<Self, String> {
        let nodes: Vec<_> = graph
            .nodes
            .iter()
            .filter(|node| selected.contains(&node.id))
            .cloned()
            .collect();
        let live: BTreeSet<_> = nodes.iter().map(|node| node.id).collect();
        let groups = graph
            .groups
            .iter()
            .filter_map(|group| {
                let mut seen = BTreeSet::new();
                let members: Vec<_> = group
                    .nodes
                    .iter()
                    .copied()
                    .filter(|id| live.contains(id) && seen.insert(*id))
                    .collect();
                (!members.is_empty()).then(|| Group {
                    name: group.name.clone(),
                    color: group.color,
                    nodes: members,
                    description: group.description.clone(),
                    collapsed: group.collapsed,
                })
            })
            .collect();

        // Capture the transitive identity of document-local definitions.
        // Never import, rewrite or bind a reference by numeric ID alone.
        let mut pending: Vec<_> = nodes.iter().filter_map(|node| node.cluster).collect();
        let mut seen = BTreeSet::new();
        let mut definitions = Vec::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let definition = graph
                .clusters
                .iter()
                .find(|definition| definition.id == id)
                .ok_or("コピーする部品の定義が見つかりません。")?;
            pending.extend(
                definition
                    .graph
                    .nodes
                    .iter()
                    .filter_map(|node| node.cluster),
            );
            definitions.push(definition.clone());
        }
        Ok(Self {
            nodes,
            groups,
            definitions,
        })
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn paste_at(&self, graph: &mut Graph, at: [f32; 2]) -> Result<BTreeSet<NodeId>, String> {
        if self.is_empty() {
            return Ok(BTreeSet::new());
        }
        let min = self.nodes.iter().fold([f32::INFINITY; 2], |min, n| {
            [min[0].min(n.position[0]), min[1].min(n.position[1])]
        });
        self.paste(graph, [at[0] - min[0], at[1] - min[1]])
    }

    pub fn paste(&self, graph: &mut Graph, offset: [f32; 2]) -> Result<BTreeSet<NodeId>, String> {
        self.apply(graph, offset, false)
    }

    fn apply(
        &self,
        graph: &mut Graph,
        offset: [f32; 2],
        retain_external: bool,
    ) -> Result<BTreeSet<NodeId>, String> {
        if self.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut candidate = graph.clone();
        let mapping = self.insert(&mut candidate, offset, retain_external)?;
        candidate.validate()?;
        *graph = candidate;
        Ok(mapping.into_values().collect())
    }

    // Only mutate an unpublished candidate. Use one map for live wires,
    // fixed-node restore wires, group members and tagged endpoints.
    fn insert(
        &self,
        candidate: &mut Graph,
        offset: [f32; 2],
        retain_external: bool,
    ) -> Result<BTreeMap<NodeId, NodeId>, String> {
        if self.nodes.len() > MAX_NODES.saturating_sub(candidate.nodes.len()) {
            return Err("ノード数の上限を超えるため追加できません。".into());
        }
        if self.groups.len() > MAX_GROUPS.saturating_sub(candidate.groups.len()) {
            return Err("グループ数の上限を超えるため追加できません。".into());
        }
        for definition in &self.definitions {
            if !candidate.clusters.iter().any(|other| other == definition) {
                return Err("貼り付け先に同じ部品の定義がありません。".into());
            }
        }
        let mut mapping = BTreeMap::new();
        for old in &self.nodes {
            let position = [
                (old.position[0] + offset[0]).clamp(-1e6, 1e6),
                (old.position[1] + offset[1]).clamp(-1e6, 1e6),
            ];
            let id = candidate.add(old.kind, position)?;
            if mapping.insert(old.id, id).is_some() {
                return Err("コピー元のノード ID が重複しています。".into());
            }
            let node = candidate
                .node_mut(id)
                .ok_or("追加したノードが見つかりません。")?;
            *node = old.clone();
            node.id = id;
            node.position = position;
        }
        let remap = |inputs: &BTreeMap<String, NodeId>| {
            inputs
                .iter()
                .filter_map(|(key, source)| {
                    mapping
                        .get(source)
                        .copied()
                        .or_else(|| retain_external.then_some(*source))
                        .map(|id| (key.clone(), id))
                })
                .collect()
        };
        for old in &self.nodes {
            let node = candidate
                .node_mut(mapping[&old.id])
                .ok_or("追加したノードが見つかりません。")?;
            node.inputs = remap(&old.inputs);
            if let (Some(baked), Some(old_baked)) = (&mut node.baked, &old.baked) {
                baked.inputs = remap(&old_baked.inputs);
            }
        }

        // Older files can contain stale annotation IDs. A fresh node must
        // not accidentally become a member of a pre-existing group.
        let fresh: BTreeSet<_> = mapping.values().copied().collect();
        for group in &mut candidate.groups {
            group.nodes.retain(|id| !fresh.contains(id));
        }
        candidate
            .groups
            .extend(self.groups.iter().map(|group| Group {
                name: group.name.clone(),
                color: group.color,
                nodes: group.nodes.iter().map(|id| mapping[id]).collect(),
                description: group.description.clone(),
                collapsed: group.collapsed,
            }));
        Ok(mapping)
    }
}

pub fn duplicate_selection(
    graph: &mut Graph,
    selected: &BTreeSet<NodeId>,
    offset: [f32; 2],
) -> Result<BTreeSet<NodeId>, String> {
    GraphClipboard::capture(graph, selected)?.apply(graph, offset, true)
}

/// Fragment of a tagged document. Port IDs and input keys remain unchanged,
/// and the relative wire order is preserved. No new graph or file format.
#[derive(Clone, Debug)]
pub struct PortClipboard {
    graph: GraphClipboard,
    wires: Vec<Wire>,
}

impl PortClipboard {
    pub fn capture(source: &PortProject, selected: &BTreeSet<NodeId>) -> Result<Self, String> {
        source.validate()?;
        let graph = GraphClipboard::capture(&source.project.graph, selected)?;
        let wires = source
            .wires
            .iter()
            .filter(|wire| selected.contains(&wire.to))
            .cloned()
            .collect();
        Ok(Self { graph, wires })
    }

    pub fn paste(
        &self,
        destination: &mut PortProject,
        offset: [f32; 2],
    ) -> Result<BTreeSet<NodeId>, String> {
        self.apply(destination, offset, false)
    }

    pub fn duplicate_selection(
        document: &mut PortProject,
        selected: &BTreeSet<NodeId>,
        offset: [f32; 2],
    ) -> Result<BTreeSet<NodeId>, String> {
        Self::capture(document, selected)?.apply(document, offset, true)
    }

    fn apply(
        &self,
        destination: &mut PortProject,
        offset: [f32; 2],
        retain_external: bool,
    ) -> Result<BTreeSet<NodeId>, String> {
        if self.graph.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut candidate = destination.clone();
        let mapping = self
            .graph
            .insert(&mut candidate.project.graph, offset, retain_external)?;
        candidate.wires.extend(self.wires.iter().filter_map(|wire| {
            let to = *mapping.get(&wire.to)?;
            let source = mapping
                .get(&wire.from.node)
                .copied()
                .or_else(|| retain_external.then_some(wire.from.node))?;
            Some(Wire {
                from: PortRef {
                    node: source,
                    port: wire.from.port,
                },
                to,
                input: wire.input.clone(),
            })
        }));
        candidate.validate()?;
        *destination = candidate;
        Ok(mapping.into_values().collect())
    }
}
