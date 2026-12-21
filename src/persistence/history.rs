//! In-memory document history. Each stack owns one full tip and reverse patches
//! between older checkpoints. Patches are private and never serialized.

use super::{HISTORY_LIMIT, Project};
use crate::annotations::{Group, Note};
use crate::cluster::ClusterDef;
use crate::model::{Graph, Node, NodeId};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};

/// Preserve the existing pre-edit checkpoint API. For edits with a known
/// outcome, prefer `commit_edit` or `transaction` so no-ops and failures
/// cannot discard a redo branch.
#[derive(Default)]
pub struct History {
    undo: SnapshotStack,
    redo: SnapshotStack,
}

impl History {
    pub fn checkpoint(&mut self, project: &Project) {
        self.store_checkpoint(Cow::Borrowed(project));
    }

    pub fn checkpoint_owned(&mut self, project: Project) {
        self.checkpoint_owned_recorded(project);
    }

    /// Report insertion even at the count limit, for session timeline metadata.
    pub fn checkpoint_owned_recorded(&mut self, project: Project) -> bool {
        self.store_checkpoint(Cow::Owned(project))
    }

    fn store_checkpoint(&mut self, project: Cow<'_, Project>) -> bool {
        let inserted = self
            .undo
            .tip
            .as_ref()
            .is_none_or(|previous| !same_project(previous, &project));
        if inserted {
            self.undo.push(project.into_owned());
        }
        self.redo.clear();
        inserted
    }

    /// Commit a completed edit (possibly a whole gesture or batch) as one
    /// checkpoint. Navigation alone is not a document edit.
    pub fn commit_edit(&mut self, before: Project, after: &Project) -> bool {
        if same_history_document(&before, after) {
            return false;
        }
        self.checkpoint_owned(before);
        true
    }

    /// Execute a fallible edit atomically. The closure owns validation of its
    /// changes; an Err restores the entire pre-edit state and leaves history
    /// untouched. Pan/zoom-only success does not invalidate redo. Panics are
    /// not caught. Use commit_edit when an owned baseline already exists.
    pub fn transaction<E>(
        &mut self,
        project: &mut Project,
        edit: impl FnOnce(&mut Project) -> Result<(), E>,
    ) -> Result<bool, E> {
        let before = project.clone();
        if let Err(error) = edit(project) {
            *project = before;
            return Err(error);
        }
        Ok(self.commit_edit(before, project))
    }

    pub fn undo(&mut self, project: &mut Project) -> bool {
        self.undo_replacing(project).is_some()
    }

    /// Returns the replaced project from the redo tip (no extra clone for
    /// consumers that need to compare the old and restored graphs).
    pub fn undo_replacing(&mut self, project: &mut Project) -> Option<&Project> {
        let mut previous = self.undo.pop()?;
        // Issued CAD object IDs are never reused, even after undo.
        previous
            .cad_scene
            .preserve_id_high_water(&project.cad_scene);
        self.redo.push(std::mem::replace(project, previous));
        self.redo.tip.as_ref()
    }

    pub fn redo(&mut self, project: &mut Project) -> bool {
        self.redo_replacing(project).is_some()
    }

    pub fn redo_replacing(&mut self, project: &mut Project) -> Option<&Project> {
        let mut next = self.redo.pop()?;
        next.cad_scene.preserve_id_high_water(&project.cad_scene);
        self.undo.push(std::mem::replace(project, next));
        self.undo.tip.as_ref()
    }

    pub fn can_undo(&self) -> bool {
        self.undo.tip.is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.redo.tip.is_some()
    }

    /// Materialize the snapshot an undo would restore without changing either
    /// stack. Callers use this to inspect draft compatibility before moving.
    pub fn peek_undo(&self) -> Option<Project> {
        self.undo.peek_pop()
    }

    /// Materialize the snapshot a redo would restore without changing either
    /// stack.
    pub fn peek_redo(&self) -> Option<Project> {
        self.redo.peek_pop()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// Patches are ordered oldest to newest; each transforms its immediate newer
/// version into the older one. A stack is independent of the live project,
/// including uncheckpointed navigation and the legacy checkpoint API.
#[derive(Default)]
struct SnapshotStack {
    tip: Option<Project>,
    older: VecDeque<ProjectDelta>,
}

impl SnapshotStack {
    fn push(&mut self, project: Project) {
        if let Some(old_tip) = self.tip.take() {
            self.older
                .push_back(ProjectDelta::between(old_tip, &project));
        }
        self.tip = Some(project);
        // Only the oldest reverse patch is dropped. No rebasing is needed.
        if self.older.len() >= HISTORY_LIMIT {
            self.older.pop_front();
        }
    }

    fn pop(&mut self) -> Option<Project> {
        let tip = self.tip.take()?;
        if let Some(patch) = self.older.pop_back() {
            // Materialize only the next tip. The returned project is moved
            // into the editor, not cloned again.
            let mut previous = tip.clone();
            patch.restore(&mut previous);
            self.tip = Some(previous);
        }
        Some(tip)
    }

    fn peek_pop(&self) -> Option<Project> {
        let tip = self.tip.as_ref()?;
        let mut previous = tip.clone();
        if let Some(patch) = self.older.back() {
            patch.clone().restore(&mut previous);
        }
        Some(previous)
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Changed payloads from the older document, not an entire second graph.
/// Store small scalar metadata unconditionally (including navigation) so a
/// restore reproduces the original snapshot, not the live view.
#[derive(Clone)]
struct ProjectDelta {
    schema_version: u32,
    name: String,
    pan: [f32; 2],
    zoom: f32,
    next_id: NodeId,
    nodes: KeyedPatch<Node>,
    clusters: KeyedPatch<ClusterDef>,
    controls: Option<Vec<NodeId>>,
    groups: Option<Vec<Group>>,
    notes: Option<Vec<Note>>,
    cad_scene: Option<crate::cad_scene::CadScene>,
}

impl ProjectDelta {
    fn between(older: Project, newer: &Project) -> Self {
        let Project {
            schema_version,
            name,
            graph,
            pan,
            zoom,
            controls,
            cad_scene,
        } = older;
        let Graph {
            nodes,
            next_id,
            clusters,
            groups,
            notes,
        } = graph;
        Self {
            schema_version,
            name,
            pan,
            zoom,
            next_id,
            nodes: KeyedPatch::between(nodes, &newer.graph.nodes, |n| n.id, same_node),
            clusters: KeyedPatch::between(clusters, &newer.graph.clusters, |c| c.id, same_cluster),
            controls: (controls != newer.controls).then_some(controls),
            groups: (groups != newer.graph.groups).then_some(groups),
            notes: (!same_slice(&notes, &newer.graph.notes, same_note)).then_some(notes),
            cad_scene: (cad_scene != newer.cad_scene).then_some(cad_scene),
        }
    }

    fn restore(self, project: &mut Project) {
        project.schema_version = self.schema_version;
        project.name = self.name;
        project.pan = self.pan;
        project.zoom = self.zoom;
        project.graph.next_id = self.next_id;
        self.nodes.restore(&mut project.graph.nodes);
        self.clusters.restore(&mut project.graph.clusters);
        if let Some(controls) = self.controls {
            project.controls = controls;
        }
        if let Some(groups) = self.groups {
            project.graph.groups = groups;
        }
        if let Some(notes) = self.notes {
            project.graph.notes = notes;
        }
        if let Some(cad_scene) = self.cad_scene {
            project.cad_scene = cad_scene;
        }
    }
}

/// Stable-ID edits usually preserve order. Insertions/deletions/reorders
/// keep runs of reusable newer elements rather than a full vector of IDs.
/// Changed elements are owned by the patch, including deleted nodes and all
/// their parameters, wires, scripts, and baked data.
#[derive(Clone)]
enum KeyedPatch<T> {
    SameOrder(Vec<(usize, T)>),
    Reordered {
        runs: Vec<Run>,
        replacements: Vec<T>,
    },
}

#[derive(Clone)]
enum Run {
    Reuse { start: usize, len: usize },
    Replace { len: usize },
}

impl Run {
    fn len(&self) -> usize {
        match self {
            Self::Reuse { len, .. } | Self::Replace { len } => *len,
        }
    }
}

impl<T> KeyedPatch<T> {
    fn between(
        older: Vec<T>,
        newer: &[T],
        id: impl Fn(&T) -> u64,
        equal: impl Fn(&T, &T) -> bool,
    ) -> Self {
        if older.len() == newer.len() && older.iter().zip(newer).all(|(a, b)| id(a) == id(b)) {
            let changes = older
                .into_iter()
                .zip(newer)
                .enumerate()
                .filter_map(|(index, (a, b))| (!equal(&a, b)).then_some((index, a)))
                .collect();
            return Self::SameOrder(changes);
        }

        let mut by_id: BTreeMap<_, _> = newer
            .iter()
            .enumerate()
            .map(|(index, value)| (id(value), index))
            .collect();
        let mut runs = Vec::new();
        let mut replacements = Vec::new();
        for old in older {
            // Remove each candidate after use. Even malformed input with
            // duplicate IDs cannot reference one source slot twice.
            let reuse = by_id
                .remove(&id(&old))
                .filter(|&index| equal(&old, &newer[index]));
            match reuse {
                Some(index) => match runs.last_mut() {
                    Some(Run::Reuse { start, len }) if *start + *len == index => {
                        *len += 1;
                    }
                    _ => runs.push(Run::Reuse {
                        start: index,
                        len: 1,
                    }),
                },
                None => {
                    replacements.push(old);
                    match runs.last_mut() {
                        Some(Run::Replace { len }) => *len += 1,
                        _ => runs.push(Run::Replace { len: 1 }),
                    }
                }
            }
        }
        Self::Reordered { runs, replacements }
    }

    fn restore(self, newer: &mut Vec<T>) {
        match self {
            Self::SameOrder(changes) => {
                for (index, old) in changes {
                    newer[index] = old;
                }
            }
            Self::Reordered { runs, replacements } => {
                let mut source: Vec<_> = std::mem::take(newer).into_iter().map(Some).collect();
                let mut replacements = replacements.into_iter();
                let mut restored = Vec::with_capacity(runs.iter().map(Run::len).sum());
                for run in runs {
                    match run {
                        // Each source slot is claimed by at most one run, so
                        // `take` always yields a value. A missing slot is
                        // skipped rather than aborting an undo.
                        Run::Reuse { start, len } => {
                            let end = start.saturating_add(len).min(source.len());
                            let start = start.min(end);
                            restored.extend(source[start..end].iter_mut().filter_map(Option::take));
                        }
                        Run::Replace { len } => {
                            restored.extend(replacements.by_ref().take(len));
                        }
                    }
                }
                debug_assert!(replacements.next().is_none());
                *newer = restored;
            }
        }
    }

    #[cfg(test)]
    fn retained_payloads(&self) -> usize {
        match self {
            Self::SameOrder(changes) => changes.len(),
            Self::Reordered { replacements, .. } => replacements.len(),
        }
    }
}

fn same_slice<T>(a: &[T], b: &[T], equal: impl Fn(&T, &T) -> bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| equal(x, y))
}

fn same_position(a: [f32; 2], b: [f32; 2]) -> bool {
    a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits()
}

// serde_json Number equality can consider -0.0 and +0.0 equal. A compressed
// history must not collapse those representations inside a baked tree.
fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) if a.is_f64() && b.is_f64() => {
            a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits)
        }
        (Value::Number(a), Value::Number(b)) => a == b && a.is_f64() == b.is_f64(),
        (Value::Array(a), Value::Array(b)) => same_slice(a, b, same_json),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((ak, av), (bk, bv))| ak == bk && same_json(av, bv))
        }
        _ => a == b,
    }
}

fn same_node(a: &Node, b: &Node) -> bool {
    a == b
        && same_position(a.position, b.position)
        && a.params
            .iter()
            .zip(&b.params)
            .all(|((ak, av), (bk, bv))| ak == bk && av.to_bits() == bv.to_bits())
        && match (&a.baked, &b.baked) {
            // A shared fixed tree is the same allocation, so it is bit-exact
            // without walking it (every frame compares the whole document).
            (Some(a), Some(b)) => {
                std::sync::Arc::ptr_eq(&a.data, &b.data) || same_json(&a.data, &b.data)
            }
            _ => true,
        }
}

fn same_note(a: &Note, b: &Note) -> bool {
    a.text == b.text && a.title == b.title && same_position(a.position, b.position)
}

fn same_cluster(a: &ClusterDef, b: &ClusterDef) -> bool {
    a.id == b.id
        && a.name == b.name
        && a.inputs == b.inputs
        && a.output == b.output
        && same_graph(&a.graph, &b.graph)
}

fn same_graph(a: &Graph, b: &Graph) -> bool {
    a.next_id == b.next_id
        && same_slice(&a.nodes, &b.nodes, same_node)
        && same_slice(&a.clusters, &b.clusters, same_cluster)
        && a.groups == b.groups
        && same_slice(&a.notes, &b.notes, same_note)
}

/// Bit-exact comparison of document edits, excluding pan and zoom.
/// Shared by the editor's gesture tracker and explicit transactions.
pub fn same_history_document(a: &Project, b: &Project) -> bool {
    a.schema_version == b.schema_version
        && a.name == b.name
        && a.controls == b.controls
        && a.cad_scene == b.cad_scene
        && same_graph(&a.graph, &b.graph)
}

fn same_project(a: &Project, b: &Project) -> bool {
    same_history_document(a, b)
        && same_position(a.pan, b.pan)
        && a.zoom.to_bits() == b.zoom.to_bits()
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
