//! Port-local immutable snapshots and on-demand projections of the existing Tree.
//! This module is independent of wire persistence and the desktop evaluator.
use super::{
    Builder, MatchMode, Path, PortTransform, Slot, apply_transform, match_reference_borrowed,
    validate_path, validate_topology,
};
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_PREVIEW_BRANCHES: usize = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeSummary {
    pub branches: usize,
    pub items: usize,
    pub empty_branches: usize,
    pub min_depth: usize,
    pub max_depth: usize,
}

fn summarize(tree: &Tree) -> TreeSummary {
    let mut summary = TreeSummary {
        branches: tree.branches.len(),
        min_depth: tree.branches.keys().map(Vec::len).min().unwrap_or(0),
        ..TreeSummary::default()
    };
    for (path, values) in &tree.branches {
        summary.items += values.len();
        summary.empty_branches += usize::from(values.is_empty());
        summary.max_depth = summary.max_depth.max(path.len());
    }
    summary
}

/// Cloning a snapshot shares the entire branch map, not only geometry payloads.
/// A validated branch replacement copies the map only when another owner exists.
#[derive(Clone, Debug)]
pub struct SharedTree {
    tree: Arc<Tree>,
    summary: TreeSummary,
    weight: usize,
}

impl SharedTree {
    pub fn new(tree: Tree) -> Result<Self, String> {
        Self::from_arc(Arc::new(tree))
    }

    pub fn from_arc(tree: Arc<Tree>) -> Result<Self, String> {
        validate_topology(&tree)?;
        Ok(Self {
            summary: summarize(&tree),
            weight: tree.weight(),
            tree,
        })
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn shared(&self) -> Arc<Tree> {
        Arc::clone(&self.tree)
    }

    pub fn shares_storage_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.tree, &other.tree)
    }

    pub fn summary(&self) -> TreeSummary {
        self.summary
    }

    pub fn weight(&self) -> usize {
        self.weight
    }

    /// Bounded, borrowed preview; explicit empty branches are included.
    pub fn preview(&self, limit: usize) -> impl Iterator<Item = (&[u32], usize)> + '_ {
        self.tree
            .branches
            .iter()
            .take(limit.min(MAX_PREVIEW_BRANCHES))
            .map(|(path, items)| (path.as_slice(), items.len()))
    }

    /// Missing is distinct from an empty branch (inspect the branch or preview).
    /// Runtime Value::Null is not yet supported by the underlying model.
    pub fn slot(&self, path: &[u32], index: usize) -> Slot<&Value> {
        match super::item(&self.tree, path, index) {
            Some(item) => Slot::Item(item),
            None => Slot::Missing,
        }
    }

    /// Identity transformations preserve the same allocation. Nontrivial
    /// transforms produce a new independently validated tree.
    pub fn transformed(&self, transform: PortTransform) -> Result<Self, String> {
        if transform == PortTransform::None {
            return Ok(self.clone());
        }
        Self::new(apply_transform(&self.tree, transform)?)
    }

    /// Validate the complete change before touching shared storage. On error
    /// both the contents and the sharing relationship are unchanged.
    pub fn replace_branch(&mut self, path: Path, values: Vec<Value>) -> Result<(), String> {
        validate_path(&path)?;
        let old = self.tree.branches.get(&path);
        if old.is_none() && self.summary.branches >= MAX_ITEMS {
            return Err("枝数の上限を超えました。".into());
        }
        let old_count = old.map_or(0, Vec::len);
        if (self.summary.items - old_count).saturating_add(values.len()) > MAX_ITEMS {
            return Err("要素数の上限を超えました。".into());
        }
        let branch_weight = |items: &[Value]| {
            items.iter().fold(path.len() + 1, |sum, value| {
                sum.saturating_add(value.weight())
            })
        };
        let old_weight = old.map_or(0, |items| branch_weight(items));
        let weight = (self.weight - old_weight).saturating_add(branch_weight(&values));
        if weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        Arc::make_mut(&mut self.tree).branches.insert(path, values);
        self.summary = summarize(&self.tree);
        self.weight = weight;
        Ok(())
    }
}

/// Keyed by the caller's stable output identifier, e.g. a PortRef.
/// Different keys need not have equal branch topology, item counts or types.
/// Logical weight is charged per port even when the Arc allocation is shared.
#[derive(Clone, Debug)]
pub struct PortTrees<K> {
    trees: BTreeMap<K, SharedTree>,
    weight: usize,
}

impl<K: Ord> Default for PortTrees<K> {
    fn default() -> Self {
        Self {
            trees: BTreeMap::new(),
            weight: 0,
        }
    }
}

impl<K: Ord> PortTrees<K> {
    pub fn get(&self, key: &K) -> Option<&SharedTree> {
        self.trees.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &SharedTree)> {
        self.trees.iter()
    }

    pub fn weight(&self) -> usize {
        self.weight
    }

    /// A failed replacement leaves the existing port and aggregate untouched.
    pub fn insert(&mut self, key: K, tree: SharedTree) -> Result<Option<SharedTree>, String> {
        let old = self.trees.get(&key);
        if old.is_none() && self.trees.len() >= MAX_ITEMS {
            return Err("出力数の上限を超えました。".into());
        }
        let weight = (self.weight - old.map_or(0, SharedTree::weight))
            .saturating_add(tree.weight());
        if weight > MAX_TOTAL_WEIGHT {
            return Err("出力の合計容量が上限を超えました。".into());
        }
        let old = self.trees.insert(key, tree);
        self.weight = weight;
        Ok(old)
    }

    pub fn remove(&mut self, key: &K) -> Option<SharedTree> {
        let removed = self.trees.remove(key)?;
        self.weight -= removed.weight();
        Some(removed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        Err("計算を中止しました。".into())
    } else {
        Ok(())
    }
}

/// Compute only the requested coordinate stream. The Point output itself can
/// share the input snapshot. Coordinates retain exact paths, order and empties.
pub fn point_coordinate(
    source: &SharedTree,
    axis: Axis,
    cancel: &dyn Fn() -> bool,
) -> Result<SharedTree, String> {
    let index = match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    };
    check_cancel(cancel)?;
    let mut branches = BTreeMap::new();
    for (path, items) in &source.tree().branches {
        check_cancel(cancel)?;
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            check_cancel(cancel)?;
            match item {
                Value::Point(point) if point.iter().all(|v| v.is_finite()) => {
                    values.push(Value::Number(point[index]));
                }
                _ => return Err("有限の点データを接続してください。".into()),
            }
        }
        branches.insert(path.clone(), values);
    }
    check_cancel(cancel)?;
    SharedTree::new(Tree { branches })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshOutput {
    Vertices,
    /// Each triangle is a branch containing three zero-based Number indices.
    Faces,
}

/// Each mesh gets an independent child path, with a further face-index
/// component for Faces. Mixed-depth inputs use a leading original-depth tag
/// on every path to prevent collisions with empty branches or other meshes.
/// This is a NODES policy; GH mesh output path equivalence is not claimed.
pub fn mesh_output(
    source: &SharedTree,
    output: MeshOutput,
    cancel: &dyn Fn() -> bool,
) -> Result<SharedTree, String> {
    check_cancel(cancel)?;
    let mixed_depth = source.summary.min_depth != source.summary.max_depth;
    let mut builder = Builder::default();
    for (path, items) in &source.tree().branches {
        check_cancel(cancel)?;
        let mut base = Vec::with_capacity(path.len() + usize::from(mixed_depth) + 2);
        if mixed_depth {
            base.push(path.len() as u32);
        }
        base.extend_from_slice(path);
        if items.is_empty() {
            builder.append(base.clone(), &[])?;
        }
        for (index, item) in items.iter().enumerate() {
            check_cancel(cancel)?;
            let Value::Mesh(mesh) = item else {
                return Err("メッシュデータを接続してください。".into());
            };
            let mut mesh_path = base.clone();
            mesh_path.push(index as u32);
            match output {
                MeshOutput::Vertices => {
                    builder.append(mesh_path.clone(), &[])?;
                    if mesh.vertices.len() > MAX_ITEMS - builder.items {
                        return Err("頂点出力の要素数が上限を超えました。".into());
                    }
                    for vertex in &mesh.vertices {
                        check_cancel(cancel)?;
                        if !vertex.iter().all(|v| v.is_finite()) {
                            return Err("メッシュの頂点が有限ではありません。".into());
                        }
                        builder.append(mesh_path.clone(), &[Value::Point(*vertex)])?;
                    }
                }
                MeshOutput::Faces => {
                    if mesh.triangles.is_empty() {
                        builder.append(mesh_path.clone(), &[])?;
                    }
                    if mesh.triangles.len() > (MAX_ITEMS - builder.items) / 3 {
                        return Err("面出力の要素数が上限を超えました。".into());
                    }
                    for (face, indices) in mesh.triangles.iter().enumerate() {
                        check_cancel(cancel)?;
                        if indices.iter().any(|&i| i as usize >= mesh.vertices.len()) {
                            return Err("メッシュの面インデックスが無効です。".into());
                        }
                        let mut face_path = mesh_path.clone();
                        face_path.push(face as u32);
                        let values = indices.map(|i| Value::Number(f64::from(i)));
                        builder.append(face_path, &values)?;
                    }
                }
            }
        }
    }
    check_cancel(cancel)?;
    SharedTree::new(builder.finish())
}

/// Reuse the bounded ordinal matcher and its lazy item enumeration; do not
/// clone complete input trees before matching. Output trees are materialized.
pub fn match_streams(
    inputs: &[SharedTree],
    mode: MatchMode,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<SharedTree>, String> {
    if inputs.len() > 64 {
        return Err("入力数の上限を超えました。".into());
    }
    let refs: Vec<&Tree> = inputs.iter().map(SharedTree::tree).collect();
    match_reference_borrowed(&refs, mode, cancel)?
        .into_iter()
        .map(SharedTree::new)
        .collect()
}
