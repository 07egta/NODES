//! Node fragments independent of document storage and OS clipboard text.
//!
//! Normal and tagged projects share node/group remapping. Only a duplicate
//! made directly from the destination may retain incoming graph wires.
use crate::{
    annotations::{Group, MAX_GROUPS},
    cluster::ClusterDef,
    model::{Graph, MAX_NODES, Node, NodeId, valid_position},
    multi_port::{PortProject, PortRef, Wire},
    persistence::{Project, check_encoded_size},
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
        self.paste(graph, self.paste_offset(at))
    }

    /// GUI paste: build and validate the whole candidate document, including
    /// the file-size budget, before replacing `project`.
    pub fn paste_at_project(
        &self,
        project: &mut Project,
        at: [f32; 2],
    ) -> Result<BTreeSet<NodeId>, String> {
        if self.is_empty() {
            return Ok(BTreeSet::new());
        }
        self.paste_project(project, self.paste_offset(at))
    }

    pub fn paste(&self, graph: &mut Graph, offset: [f32; 2]) -> Result<BTreeSet<NodeId>, String> {
        self.apply(graph, offset, false)
    }

    pub fn paste_project(
        &self,
        project: &mut Project,
        offset: [f32; 2],
    ) -> Result<BTreeSet<NodeId>, String> {
        self.apply_project(project, offset, false)
    }

    fn paste_offset(&self, at: [f32; 2]) -> [f32; 2] {
        let min = self.nodes.iter().fold([f32::INFINITY; 2], |min, n| {
            [min[0].min(n.position[0]), min[1].min(n.position[1])]
        });
        [at[0] - min[0], at[1] - min[1]]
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

    fn apply_project(
        &self,
        project: &mut Project,
        offset: [f32; 2],
        retain_external: bool,
    ) -> Result<BTreeSet<NodeId>, String> {
        if self.is_empty() {
            return Ok(BTreeSet::new());
        }
        // One document clone replaces the existing graph clone. The clipboard
        // is published only after both validation and the save-size budget pass.
        let mut candidate = project.clone();
        let mapping = self.insert(&mut candidate.graph, offset, retain_external)?;
        candidate.validate()?;
        if let Err(error) = check_encoded_size(&candidate) {
            return Err(format!(
                "追加後の作品ファイルが上限（8 MB）を超えるため追加できません。追加するノードを減らすか、大きな値を削除してから再試行してください（{error}）"
            ));
        }
        *project = candidate;
        Ok(mapping.into_values().collect())
    }

    // Keep the fragment rigid at the canvas boundary. Clamping each node
    // independently collapses spacing and can put several cards on one point.
    fn constrained_offset(&self, requested: [f32; 2]) -> Result<[f64; 2], String> {
        if !requested.into_iter().all(f32::is_finite) {
            return Err("ノードの移動量が無効です。".into());
        }
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for node in &self.nodes {
            if !valid_position(node.position) {
                return Err("コピー元のノードの位置が無効です。".into());
            }
            for (axis, value) in node.position.into_iter().enumerate() {
                let value = f64::from(value);
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        // The existing valid_position contract bounds each coordinate to ±1e6.
        // Compute in f64 and round only the final stored f32 coordinate.
        Ok(std::array::from_fn(|axis| {
            f64::from(requested[axis]).clamp(-1e6 - min[axis], 1e6 - max[axis])
        }))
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
        let offset = self.constrained_offset(offset)?;
        let mut mapping = BTreeMap::new();
        for old in &self.nodes {
            let position =
                std::array::from_fn(|axis| (f64::from(old.position[axis]) + offset[axis]) as f32);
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

/// GUI duplicate: same atomic whole-document guard as paste, while retaining
/// incoming graph wires from the duplicated selection.
pub fn duplicate_selection_in_project(
    project: &mut Project,
    selected: &BTreeSet<NodeId>,
    offset: [f32; 2],
) -> Result<BTreeSet<NodeId>, String> {
    GraphClipboard::capture(&project.graph, selected)?.apply_project(project, offset, true)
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

/// GUI cluster-editor duplicate. The edited cluster view is installed into a
/// copy of the parent root for validation and the save-size check, then only
/// the view is published. A rejected duplicate leaves `view` and `root` intact.
pub fn duplicate_selection_in_cluster(
    parent: &crate::persistence::Project,
    root: &Graph,
    cluster_id: u64,
    view: &mut Graph,
    selected: &BTreeSet<NodeId>,
    offset: [f32; 2],
) -> Result<BTreeSet<NodeId>, String> {
    if selected.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut candidate_view = view.clone();
    candidate_view.clusters.clone_from(&root.clusters);
    let mapping = duplicate_selection(&mut candidate_view, selected, offset)?;
    candidate_view.clusters.clear();
    candidate_view.validate()?;
    let mut candidate_root = root.clone();
    let index = candidate_root
        .clusters
        .iter()
        .position(|definition| definition.id == cluster_id)
        .ok_or("部品定義が見つかりません")?;
    candidate_root.clusters[index].graph = candidate_view;
    let candidate = parent.with_graph(candidate_root);
    candidate.validate()?;
    if let Err(error) = crate::persistence::check_encoded_size(&candidate) {
        return Err(format!(
            "部品内の複製後の作品ファイルが上限（8 MB）を超えるため複製できません。複製するノードを減らすか、大きな値を削除してから再試行してください（{error}）"
        ));
    }
    let mut candidate_graph = candidate.graph;
    let candidate_view = std::mem::take(&mut candidate_graph.clusters[index].graph);
    *view = candidate_view;
    Ok(mapping)
}

#[cfg(test)]
mod cluster_size_tests {
    use super::*;
    use crate::model::NodeKind;
    use crate::persistence::{MAX_PROJECT_BYTES, Project};

    fn pad_project_near_limit(project: &mut Project, reserve: usize) {
        let max_script = crate::script::MAX_SCRIPT_BYTES;
        let target = MAX_PROJECT_BYTES.saturating_sub(reserve);
        let before = serde_json::to_vec_pretty(project).unwrap().len() + 1;
        assert!(before < target);
        let count = (target - before).div_ceil(max_script - 1);
        let mut padding = Vec::with_capacity(count);
        for _ in 0..count {
            let id = project.graph.add(NodeKind::Script, [0., -100.]).unwrap();
            project.graph.node_mut(id).unwrap().script = "x".into();
            padding.push(id);
        }
        let size = serde_json::to_vec_pretty(project).unwrap().len() + 1;
        let mut needed = target.saturating_sub(size);
        for id in padding {
            if needed == 0 {
                break;
            }
            let take = needed.min(max_script - 1);
            project.graph.node_mut(id).unwrap().script = "x".repeat(take + 1);
            needed -= take;
        }
        assert_eq!(needed, 0);
        assert_eq!(
            serde_json::to_vec_pretty(project).unwrap().len() + 1,
            target
        );
    }

    fn cluster_fixture(
        count: usize,
        reserve: usize,
    ) -> (Project, Project, Graph, Graph, u64, BTreeSet<NodeId>) {
        let mut payload = "// linked worksheet revision\n".repeat(265);
        payload.push('1');
        let mut graph = Graph::default();
        let mut previous = None;
        let mut selected = Vec::new();
        for index in 0..count {
            let id = graph.add(NodeKind::Add, [index as f32 * 220., 0.]).unwrap();
            graph.node_mut(id).unwrap().script = payload.clone();
            if let Some(previous) = previous {
                graph.connect(previous, id, "a").unwrap();
                graph.connect(previous, id, "b").unwrap();
            }
            selected.push(id);
            previous = Some(id);
        }
        let instance = crate::cluster::group_nodes(&mut graph, &selected, "part").unwrap();
        let cluster_id = graph.node(instance).unwrap().cluster.unwrap();
        let view = graph
            .clusters
            .iter()
            .find(|definition| definition.id == cluster_id)
            .unwrap()
            .graph
            .clone();
        let selected_inner: BTreeSet<NodeId> = view.nodes.iter().map(|node| node.id).collect();
        let mut project = Project::new("cluster size", graph);
        if reserve > 0 {
            pad_project_near_limit(&mut project, reserve);
        }
        project.validate().unwrap();
        let encoded = crate::persistence::encode_normal_copy(&project).unwrap();
        if reserve > 0 {
            assert!(encoded.len() < MAX_PROJECT_BYTES);
        }
        let root = project.graph.clone();
        let parent = project.with_graph(Graph::default());
        (project, parent, view, root, cluster_id, selected_inner)
    }

    #[test]
    fn cluster_duplicate_rejected_near_limit_keeps_view_and_root_unchanged() {
        let (_project, parent, mut view, root, cluster_id, selected) = cluster_fixture(128, 64);
        let view_before = view.clone();
        let root_before = root.clone();
        let error = duplicate_selection_in_cluster(
            &parent,
            &root,
            cluster_id,
            &mut view,
            &selected,
            [28., 28.],
        )
        .unwrap_err();
        assert!(error.contains("8 MB"), "{error}");
        assert_eq!(view, view_before);
        assert_eq!(root, root_before);
    }

    #[test]
    fn cluster_duplicate_normal_project_still_succeeds() {
        let (_project, parent, mut view, root, cluster_id, selected) = cluster_fixture(8, 0);
        let root_before = root.clone();
        let ids = duplicate_selection_in_cluster(
            &parent,
            &root,
            cluster_id,
            &mut view,
            &selected,
            [28., 28.],
        )
        .unwrap();
        assert_eq!(ids.len(), selected.len());
        assert_eq!(view.nodes.len(), selected.len() * 2);
        assert!(view.validate().is_ok());
        assert_eq!(root, root_before);
    }

    #[test]
    fn cluster_duplicate_over_node_cap_is_rejected_before_view_mutation() {
        let (_project, parent, mut view, root, cluster_id, selected) = cluster_fixture(129, 0);
        let view_before = view.clone();
        let root_before = root.clone();
        let error = duplicate_selection_in_cluster(
            &parent,
            &root,
            cluster_id,
            &mut view,
            &selected,
            [28., 28.],
        )
        .unwrap_err();
        assert!(error.contains("256"), "{error}");
        assert_eq!(view, view_before);
        assert_eq!(root, root_before);
    }

    #[test]
    fn cluster_duplicate_to_exact_node_cap_remains_valid() {
        let (_project, parent, mut view, root, cluster_id, selected) = cluster_fixture(128, 0);
        let root_before = root.clone();
        let ids = duplicate_selection_in_cluster(
            &parent,
            &root,
            cluster_id,
            &mut view,
            &selected,
            [28., 28.],
        )
        .unwrap();
        assert_eq!(ids.len(), selected.len());
        assert_eq!(view.nodes.len(), 256);
        assert!(view.validate().is_ok());
        assert_eq!(root, root_before);
    }
}
