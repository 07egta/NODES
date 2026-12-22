//! Bounded, deterministic data-tree operations independent of geometry.
//! GH1-inspired matching; see docs/DATA_TREE_ENGINE.md for deliberate differences.
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::collections::{BTreeMap, BTreeSet, btree_map};
use std::fmt::Write as _;

pub type Path = Vec<u32>;
pub const MAX_DEPTH: usize = 32;
pub const MATCH_PARAM: &str = "__data_matching";
pub const PORT_PREFIX: &str = "__tree_port:";
/// Per-input wire drawing: 0 default, 1 faint, 2 hidden (display only).
pub const WIRE_PREFIX: &str = "__wire:";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MatchMode {
    Shortest,
    #[default]
    Longest,
    Cross,
}
impl MatchMode {
    pub fn from_number(n: f64) -> Result<Self, String> {
        match n {
            0. => Ok(Self::Longest),
            1. => Ok(Self::Shortest),
            2. => Ok(Self::Cross),
            _ => Err("データ照合方式が無効です。".into()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PortTransform {
    #[default]
    None,
    Flatten,
    Graft,
    Simplify,
    /// Reverse the item order inside every branch (paths stay as they are).
    Reverse,
    /// Give every curve the parameter range [0, 1]. Other values pass unchanged.
    Reparameterize,
}
impl PortTransform {
    pub fn from_number(n: f64) -> Result<Self, String> {
        match n {
            0. => Ok(Self::None),
            1. => Ok(Self::Flatten),
            2. => Ok(Self::Graft),
            3. => Ok(Self::Simplify),
            4. => Ok(Self::Reverse),
            5. => Ok(Self::Reparameterize),
            _ => Err("データツリー変換が無効です。".into()),
        }
    }
}

/// A missing location and a present null are distinct, even though the current
/// graph Value type does not yet represent null. Useful for future typed ports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot<T> {
    Missing,
    Null,
    Item(T),
}

pub fn path_text(path: &[u32]) -> String {
    // Write directly into one string rather than allocating one string per
    // index and a temporary vector. Reserve the minimum common-case length.
    let mut text = String::with_capacity(path.len().saturating_mul(2).saturating_add(2));
    text.push('{');
    for (i, index) in path.iter().enumerate() {
        if i != 0 {
            text.push(';');
        }
        // Formatting into a String cannot return a formatting error.
        let _ = write!(&mut text, "{index}");
    }
    text.push('}');
    text
}

pub fn validate_path(path: &[u32]) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_DEPTH || path.iter().any(|&n| n > i32::MAX as u32) {
        return Err("パスは 1〜32 個の非負 32 ビット符号付き整数です。".into());
    }
    Ok(())
}

pub fn validate_topology(tree: &Tree) -> Result<(), String> {
    validated_weight(tree).map(|_| ())
}

/// Return the already checked logical weight so repacking can reuse it.
fn validated_weight(tree: &Tree) -> Result<usize, String> {
    if tree.branches.len() > MAX_ITEMS {
        return Err("データツリーが容量の上限を超えました。".into());
    }
    // Count, weigh and inspect paths in a single ordered traversal. Keep the
    // old capacity-error precedence even when an earlier path is invalid.
    let mut count = 0usize;
    let mut weight = 0usize;
    let mut path_error = None;
    for (path, items) in &tree.branches {
        count = count.saturating_add(items.len());
        if count > MAX_ITEMS {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        weight = weight.saturating_add(path.len()).saturating_add(1);
        if weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        for item in items {
            weight = weight.saturating_add(item.weight());
            if weight > MAX_TOTAL_WEIGHT / 2 {
                return Err("データツリーが容量の上限を超えました。".into());
            }
        }
        if path_error.is_none() {
            path_error = validate_path(path).err();
        }
    }
    if let Some(error) = path_error {
        return Err(error);
    }
    Ok(weight)
}

/// Repacking preserves the item count and payload weight, but may introduce
/// more path overhead. Check the destination before allocating its lists.
fn check_repack_weight(
    source: &Tree,
    source_weight: usize,
    destination_path_weight: usize,
) -> Result<(), String> {
    let source_path_weight: usize = source.branches.keys().map(|p| p.len() + 1).sum();
    let payload_weight = source_weight - source_path_weight;
    if payload_weight.saturating_add(destination_path_weight) > MAX_TOTAL_WEIGHT / 2 {
        return Err("データツリーが容量の上限を超えました。".into());
    }
    Ok(())
}

/// Incremental checks happen before cloning, including for geometry payloads.
///
/// Most producers (graft, entwine, partition, shift, matching) emit paths in
/// strictly ascending order. While that holds, branches are pushed onto a
/// sorted run without any map search and the map is bulk-built once, in
/// linear time, by `finish`. The first descending path moves the run into the
/// map (also a linear bulk build) and every later append uses the map, so
/// collision order and empty-branch behaviour are exactly the same as before.
/// A switch made just before a rejected append keeps the same branches, so a
/// failed append still leaves the logical content unchanged.
#[derive(Default)]
struct Builder {
    /// Strictly ascending, unique paths. Empty once `tree` is in use.
    run: Vec<(Path, Vec<Value>)>,
    tree: Tree,
    items: usize,
    weight: usize,
}
enum BranchSlot<'a> {
    New,
    Last(&'a mut Vec<Value>),
    Map(Option<&'a mut Vec<Value>>),
}
impl Builder {
    fn len(&self) -> usize {
        self.run.len() + self.tree.branches.len()
    }
    fn slot(&mut self, path: &[u32]) -> BranchSlot<'_> {
        if self.tree.branches.is_empty() {
            match self.run.last().map(|(last, _)| path.cmp(last)) {
                None | Some(std::cmp::Ordering::Greater) => return BranchSlot::New,
                Some(std::cmp::Ordering::Equal) => {
                    return BranchSlot::Last(&mut self.run.last_mut().expect("non-empty run").1);
                }
                // A descending path: switch to the map once, keeping order.
                Some(std::cmp::Ordering::Less) => {
                    self.tree.branches = std::mem::take(&mut self.run).into_iter().collect();
                }
            }
        }
        BranchSlot::Map(self.tree.branches.get_mut(path))
    }
    fn append(&mut self, path: &[u32], items: &[Value]) -> Result<(), String> {
        validate_path(path)?;
        // One lookup for existing branches; on a miss, allocate a key only
        // after all preflight checks. Do not clone keys on hits.
        let at_capacity = self.len() >= MAX_ITEMS;
        let (count, mut weight) = (self.items, self.weight);
        let branch = match self.slot(path) {
            BranchSlot::New | BranchSlot::Map(None) => None,
            BranchSlot::Last(branch) | BranchSlot::Map(Some(branch)) => Some(branch),
        };
        let new = branch.is_none();
        if new && at_capacity {
            return Err("枝数の上限を超えました。".into());
        }
        let count = count
            .checked_add(items.len())
            .ok_or("要素数のオーバーフロー")?;
        if new {
            weight = weight.saturating_add(path.len() + 1);
        }
        for item in items {
            weight = weight.saturating_add(item.weight());
        }
        if count > MAX_ITEMS || weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        // Allocate an owned path only when the branch is first inserted.
        if let Some(branch) = branch {
            branch.extend_from_slice(items);
        } else {
            self.insert_new(path.to_vec(), items.to_vec());
        }
        self.items = count;
        self.weight = weight;
        Ok(())
    }
    /// Insert a branch whose path is known to be absent (no budget checks).
    fn insert_new(&mut self, path: Path, items: Vec<Value>) {
        if self.tree.branches.is_empty() && self.run.last().is_none_or(|(last, _)| path > *last) {
            self.run.push((path, items));
        } else {
            if !self.run.is_empty() {
                self.tree.branches = std::mem::take(&mut self.run).into_iter().collect();
            }
            self.tree.branches.insert(path, items);
        }
    }
    fn finish(mut self) -> Tree {
        if self.tree.branches.is_empty() {
            // Strictly ascending unique keys: a linear bulk build.
            self.tree.branches = self.run.into_iter().collect();
        }
        self.tree
    }
}

pub fn flatten(tree: &Tree) -> Result<Tree, String> {
    flatten_to(tree, &[0])
}

/// Flatten in sorted path order into an explicitly selected, validated path.
/// The default wrapper keeps the existing {0} output.
pub fn flatten_to(tree: &Tree, destination: &[u32]) -> Result<Tree, String> {
    validate_path(destination)?;
    let weight = validated_weight(tree)?;
    check_repack_weight(tree, weight, destination.len() + 1)?;
    // The topology pass already checks the item bound. Reserve exactly once
    // and clone only the Value handles (large geometry remains Arc-shared).
    let mut values = Vec::with_capacity(tree.item_count());
    for branch in tree.branches.values() {
        values.extend_from_slice(branch);
    }
    Ok(Tree {
        branches: BTreeMap::from([(destination.to_vec(), values)]),
    })
}

/// Owned Flatten fast path for callers able to relinquish their input tree.
/// Retains the same {0} topology, sorted branch/item order and preflight
/// errors as the borrowed API. It moves Value handles rather than cloning them
/// and reuses the exact existing branch buffer for single-branch trees.
/// Multi-branch trees use a single preallocated destination buffer. The borrowed flatten() remains unchanged for callers
/// that must keep their input.
pub fn flatten_owned(tree: Tree) -> Result<Tree, String> {
    let weight = validated_weight(&tree)?;
    check_repack_weight(&tree, weight, 2)?;
    let total = tree.item_count();
    let mut branches = tree.branches;
    if branches.len() == 1 {
        // Even a different path can be renamed without touching its items.
        let (_, values) = branches.pop_first().expect("one checked branch");
        return Ok(Tree {
            branches: BTreeMap::from([(vec![0], values)]),
        });
    }
    if branches.is_empty() {
        return Ok(Tree {
            branches: BTreeMap::from([(vec![0], Vec::new())]),
        });
    }
    // With one branch, its buffer was transferred above. For multiple
    // branches, move values in lexicographic path order into one allocation,
    // preserving each branch's item order without cloning any Value.
    let mut values = Vec::with_capacity(total);
    for (_, branch) in branches {
        values.extend(branch);
    }
    Ok(Tree {
        branches: BTreeMap::from([(vec![0], values)]),
    })
}

pub fn graft(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    let mut b = Builder::default();
    // One extra slot allows Builder to reject over-depth children exactly
    // as before, without allocating a temporary owned path for each item.
    let mut scratch = [0; MAX_DEPTH + 1];
    for (path, values) in &tree.branches {
        // NODES deliberately retains explicit empty branches.
        if values.is_empty() {
            b.append(path, &[])?;
            continue;
        }
        let p = &mut scratch[..=path.len()];
        p[..path.len()].copy_from_slice(path);
        for (i, value) in values.iter().enumerate() {
            p[path.len()] = u32::try_from(i).map_err(|_| "枝番号が大きすぎます。")?;
            // Mixed-depth paths can collide: append, never overwrite.
            b.append(p, std::slice::from_ref(value))?;
        }
    }
    Ok(b.finish())
}

/// Reverse the item order inside each branch. Paths and branch order stay.
/// (Grasshopper's port "Reverse" works on each list; the exact tree-level
/// behaviour of GH1 is not confirmed here.)
pub fn reverse(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    // Reversal changes neither topology nor logical weight. Clone once, then
    // reorder each list in place instead of looking up and cloning its path
    // for every item. Arc-backed geometry remains shared.
    let mut result = tree.clone();
    for values in result.branches.values_mut() {
        values.reverse();
    }
    Ok(result)
}

pub fn simplify(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    let Some(first) = tree.branches.keys().next() else {
        return Ok(Tree::default());
    };
    if tree.branches.len() == 1 {
        return remap_paths(tree, |_| Ok(vec![*first.last().unwrap_or(&0)]));
    }
    // Only compare columns that exist in every path. A shared column
    // need not be a prefix: it can follow a varying column at mixed depths.
    let min_depth = tree.branches.keys().map(Vec::len).min().unwrap_or(1);
    let mut remove: Vec<_> = (0..min_depth)
        .filter(|&i| tree.branches.keys().all(|p| p[i] == first[i]))
        .collect();
    // A path may never be empty. If the shortest path is a shared prefix,
    // retain its last index, as in the previous mixed-depth policy.
    if remove.len() == min_depth {
        remove.truncate(min_depth.saturating_sub(1));
    }
    remap_paths(tree, |p| {
        Ok(p.iter()
            .enumerate()
            .filter_map(|(i, &index)| (!remove.contains(&i)).then_some(index))
            .collect())
    })
}

pub fn trim(tree: &Tree, levels: usize) -> Result<Tree, String> {
    remap_paths(tree, |p| {
        Ok(p[..p.len().saturating_sub(levels).max(1)].to_vec())
    })
}

/// Remove leading indices for positive offsets and trailing indices for negative
/// offsets. Zero is an identity. Unlike legacy trim, an insufficient path depth
/// is an error, never a silent clamp or loss of data. Collisions concatenate in
/// source-path order; explicit empty branches are retained.
pub fn shift_paths(tree: &Tree, offset: i32) -> Result<Tree, String> {
    let levels = offset.unsigned_abs() as usize;
    remap_paths(tree, |path| {
        if levels >= path.len() {
            return Err("移動する階層数が枝の深さ以上です。".into());
        }
        if offset >= 0 {
            Ok(path[levels..].to_vec())
        } else {
            Ok(path[..path.len() - levels].to_vec())
        }
    })
}

pub fn remap_paths(
    tree: &Tree,
    mut f: impl FnMut(&[u32]) -> Result<Path, String>,
) -> Result<Tree, String> {
    validate_topology(tree)?;
    let mut b = Builder::default();
    for (path, items) in &tree.branches {
        b.append(&f(path)?, items)?;
    }
    Ok(b.finish())
}

pub fn merge(trees: &[Tree]) -> Result<Tree, String> {
    merge_iter(trees)
}

pub(crate) fn merge_iter<'a>(trees: impl IntoIterator<Item = &'a Tree>) -> Result<Tree, String> {
    let mut b = Builder::default();
    for t in trees {
        validate_topology(t)?;
        for (p, v) in &t.branches {
            b.append(p, v)?;
        }
    }
    Ok(b.finish())
}

pub fn entwine(trees: &[Tree]) -> Result<Tree, String> {
    entwine_iter(trees)
}

pub(crate) fn entwine_iter<'a>(trees: impl IntoIterator<Item = &'a Tree>) -> Result<Tree, String> {
    let mut b = Builder::default();
    let mut scratch = [0; MAX_DEPTH + 1];
    for (i, t) in trees.into_iter().enumerate() {
        validate_topology(t)?;
        let prefix = u32::try_from(i).map_err(|_| "入力数が多すぎます。")?;
        scratch[0] = prefix;
        for (p, v) in &t.branches {
            let path = &mut scratch[..=p.len()];
            path[1..].copy_from_slice(p);
            b.append(path, v)?;
        }
    }
    Ok(b.finish())
}

pub fn branch<'a>(tree: &'a Tree, path: &[u32]) -> Option<&'a [Value]> {
    tree.branches.get(path).map(Vec::as_slice)
}
pub fn item<'a>(tree: &'a Tree, path: &[u32], index: usize) -> Option<&'a Value> {
    branch(tree, path)?.get(index)
}

pub fn statistics(tree: &Tree) -> Vec<(Path, usize)> {
    tree.branches
        .iter()
        .map(|(p, v)| (p.clone(), v.len()))
        .collect()
}

pub fn prune_empty(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    let mut b = Builder::default();
    for (p, v) in &tree.branches {
        if !v.is_empty() {
            b.append(p, v)?;
        }
    }
    Ok(b.finish())
}

pub fn unflatten(data: &Tree, guide: &Tree) -> Result<Tree, String> {
    let weight = validated_weight(data)?;
    validate_topology(guide)?;
    if data.item_count() != guide.item_count() {
        return Err("ガイドとデータの要素数が一致しません。".into());
    }
    let path_weight = guide.branches.keys().map(|p| p.len() + 1).sum();
    check_repack_weight(data, weight, path_weight)?;

    // Stream borrowed items directly into the destination. The guide contains
    // only topology: its payload values are not copied. Guide paths are unique
    // and ascending, so the map is bulk-built once, not searched per branch.
    let mut source = data.branches.values().flatten();
    let branches = guide
        .branches
        .iter()
        .map(|(path, guide_values)| {
            let mut values = Vec::with_capacity(guide_values.len());
            values.extend(source.by_ref().take(guide_values.len()).cloned());
            (path.clone(), values)
        })
        .collect();
    Ok(Tree { branches })
}

/// Transpose a rectangular tree. Ragged data are rejected instead of silently dropped.
pub fn flip_matrix(tree: &Tree) -> Result<Tree, String> {
    let weight = validated_weight(tree)?;
    let Some((first_path, first)) = tree.branches.first_key_value() else {
        return Ok(Tree::default());
    };
    let width = first.len();
    if tree.branches.iter().any(|(p, v)| {
        p.len() != first_path.len()
            || p[..p.len() - 1] != first_path[..first_path.len() - 1]
            || v.len() != width
    }) {
        return Err("同じ親パスの長方形データだけを転置できます。".into());
    }
    if width == 0 {
        return Ok(tree.clone());
    }
    // Width is bounded by the validated input's item count (MAX_ITEMS).
    // Every destination column has one unique path of the original depth.
    check_repack_weight(tree, weight, width * (first_path.len() + 1))?;
    // Column paths are unique and ascending: collect, then bulk-build once.
    let branches = (0..width)
        .map(|col| {
            let mut path = Vec::with_capacity(first_path.len());
            path.extend_from_slice(&first_path[..first_path.len() - 1]);
            path.push(col as u32);
            let values = tree.branches.values().map(|row| row[col].clone()).collect();
            (path, values)
        })
        .collect();
    Ok(Tree { branches })
}

pub fn apply_transform(tree: &Tree, mode: PortTransform) -> Result<Tree, String> {
    match mode {
        PortTransform::None => {
            validate_topology(tree)?;
            Ok(tree.clone())
        }
        PortTransform::Flatten => flatten(tree),
        PortTransform::Graft => graft(tree),
        PortTransform::Simplify => simplify(tree),
        PortTransform::Reverse => reverse(tree),
        PortTransform::Reparameterize => {
            validate_topology(tree)?;
            reparameterize_curves(tree)
        }
    }
}

/// Reparameterize: each curve with exact geometry gets the parameter range [0, 1].
/// Curves without exact geometry (legacy polylines) and other values are kept.
fn reparameterize_curves(tree: &Tree) -> Result<Tree, String> {
    let mut out = tree.clone();
    let mut preview_budget = 16_384usize;
    // The input keeps its Arc values alive, so a pointer key remains valid for
    // this pass. Repeated values need only one rebuilt knot basis.
    let mut normalized_curves = std::collections::HashMap::new();
    for (path, values) in &mut out.branches {
        for (index, value) in values.iter_mut().enumerate() {
            if let Value::Curve(curve) = value
                && let Some(geometry) = &curve.geometry
            {
                let key = std::sync::Arc::as_ptr(curve);
                let normalized = match normalized_curves.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let at_item = |error: String| {
                            format!("枝 {} 項目 {}: {error}", path_text(path), index + 1)
                        };
                        let normalized = geometry.unit_domain().map_err(at_item)?;
                        let curve = if normalized == *geometry {
                            curve.clone()
                        } else {
                            let mut next = (**curve).clone();
                            let [a, b] = geometry.domain();
                            let (lo, hi) = (a.min(b), a.max(b));
                            let span = hi - lo;
                            // A coarse native clock can give many identical
                            // display samples even when exact geometry bends.
                            // Keep existing approximation on well-conditioned
                            // clocks; rebuild once per shared Arc in this pass.
                            let spacing = (lo.next_up() - lo).max(hi - hi.next_down());
                            if spacing >= span * 1e-6 {
                                let segments = next
                                    .points
                                    .len()
                                    .saturating_sub(1)
                                    .clamp(4, crate::curve_geometry::MAX_PREVIEW);
                                let knots = normalized.as_nurbs().map_or(0, |n| n.knots().len());
                                let work = knots.saturating_add(segments).saturating_add(48);
                                preview_budget = preview_budget.checked_sub(work).ok_or_else(|| {
                                    at_item("再パラメータ化後の表示を安全に更新できる上限を超えました。".into())
                                })?;
                                next.closed = normalized.closed().map_err(at_item)?;
                                next.points =
                                    normalized.preview(segments, &|| false).map_err(at_item)?;
                                if next.points.len() < 2 {
                                    return Err(at_item(
                                        "再パラメータ化後の表示点が不足しています。".into(),
                                    ));
                                }
                            }
                            next.geometry = Some(normalized);
                            std::sync::Arc::new(next)
                        };
                        entry.insert(curve)
                    }
                };
                *value = Value::Curve(normalized.clone());
            }
        }
    }
    Ok(out)
}

/// Paths and borrowed input lists for one branch invocation. No geometry is cloned.
pub struct BranchMatch<'a> {
    pub path: Path,
    pub lists: Vec<&'a [Value]>,
}

/// GH1 tutorial's ordinal branch matching, repeating the final branch.
/// Topology selection is a NODES policy: greatest branch count, then deepest
/// path, then first port. Exact GH1 mixed-depth topology needs oracle tests.
pub fn match_branches(inputs: &[Tree]) -> Result<Vec<BranchMatch<'_>>, String> {
    if inputs.len() > 64 {
        return Err("入力数の上限を超えました。".into());
    }
    Ok(branch_matches(&inputs.iter().collect::<Vec<_>>())?.collect())
}

/// Opt-in topology for GH1's documented all-item-input master-path example.
/// It does not change existing projects or claim list/tree-access or GH2 parity.
pub fn match_branches_gh1_items(inputs: &[Tree]) -> Result<Vec<BranchMatch<'_>>, String> {
    Ok(branch_matches_with_topology(&inputs.iter().collect::<Vec<_>>(), true)?.collect())
}

pub(crate) struct BranchMatches<'a> {
    paths: Option<btree_map::Keys<'a, Path, Vec<Value>>>,
    lanes: Vec<BranchLane<'a>>,
    remaining: usize,
    extension: Option<Path>,
}

struct BranchLane<'a> {
    branches: btree_map::Values<'a, Path, Vec<Value>>,
    last: &'a [Value],
}

impl<'a> Iterator for BranchMatches<'a> {
    type Item = BranchMatch<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let path = if let Some(path) = self.paths.as_mut()?.next() {
            path.clone()
        } else {
            // The last-index extension was range-checked before iteration.
            let path = self.extension.as_mut()?;
            *path.last_mut()? += 1;
            path.clone()
        };
        self.remaining -= 1;
        let lists = self
            .lanes
            .iter_mut()
            .map(|lane| {
                if let Some(branch) = lane.branches.next() {
                    lane.last = branch.as_slice();
                }
                lane.last
            })
            .collect();
        Some(BranchMatch { path, lists })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

/// Legacy exact-path matching. Preserve a non-root single input path and
/// broadcast single branches only when there is no value at the same path.
/// Unlike ordinal matching, two mismatched multi-branch inputs do not repeat
/// or align by ordinal position. The caller retains the evaluation budgets.
pub(crate) fn legacy_branch_matches<'a, T: AsRef<Tree> + 'a>(
    inputs: &'a [T],
) -> impl Iterator<Item = BranchMatch<'a>> + 'a {
    let mut paths = BTreeSet::new();
    for tree in inputs
        .iter()
        .map(AsRef::as_ref)
        .filter(|tree| tree.branches.len() > 1 || tree.branches.keys().any(|p| p.as_slice() != [0]))
    {
        paths.extend(tree.branches.keys().cloned());
    }
    if paths.is_empty() {
        for tree in inputs.iter().map(AsRef::as_ref) {
            paths.extend(tree.branches.keys().cloned());
        }
    }
    paths.into_iter().map(move |path| {
        let lists = inputs
            .iter()
            .map(AsRef::as_ref)
            .map(|tree| {
                tree.branches
                    .get(&path)
                    .or_else(|| {
                        if tree.branches.len() == 1 {
                            tree.branches.values().next()
                        } else {
                            None
                        }
                    })
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
            })
            .collect();
        BranchMatch { path, lists }
    })
}

/// Lazily match borrowed input trees without cloning their branch maps or values.
pub(crate) fn branch_matches<'a>(inputs: &[&'a Tree]) -> Result<BranchMatches<'a>, String> {
    branch_matches_with_topology(inputs, false)
}

fn branch_matches_with_topology<'a>(
    inputs: &[&'a Tree],
    gh1_item_topology: bool,
) -> Result<BranchMatches<'a>, String> {
    if inputs.len() > 64 {
        return Err("入力数の上限を超えました。".into());
    }
    let mut master = None;
    let mut best = (0, 0);
    let mut count = 0;
    for &tree in inputs {
        validate_topology(tree)?;
        count = count.max(tree.branches.len());
        let depth = tree.branches.keys().map(Vec::len).max().unwrap_or(0);
        let score = if gh1_item_topology {
            (depth, 0)
        } else {
            (tree.branches.len(), depth)
        };
        if score > best {
            best = score;
            master = Some(tree);
        }
    }
    let mut extension = None;
    if let Some(tree) = master {
        let extra = count - tree.branches.len();
        if extra > 0 {
            let (last, _) = tree
                .branches
                .last_key_value()
                .ok_or("出力パスがありません。")?;
            let last_index = u64::from(*last.last().ok_or("出力パスがありません。")?);
            if last_index + extra as u64 > i32::MAX as u64 {
                return Err("出力パスの番号が範囲外です。".into());
            }
            extension = Some(last.clone());
        }
    }
    Ok(BranchMatches {
        paths: master.map(|tree| tree.branches.keys()),
        remaining: count,
        extension,
        lanes: inputs
            .iter()
            .map(|tree| BranchLane {
                branches: tree.branches.values(),
                last: &[],
            })
            .collect(),
    })
}

/// Check the existing Cross combination budget as the product grows. An empty
/// lane anywhere means zero tuples, even if preceding lengths exceed the budget.
fn cross_cardinality(lists: &[&[Value]], remaining: usize) -> Result<usize, String> {
    if lists.is_empty() || lists.iter().any(|list| list.is_empty()) {
        return Ok(0);
    }
    let limit = remaining.min(MAX_ITEMS);
    let mut count = 1usize;
    for list in lists {
        count = count
            .checked_mul(list.len())
            .ok_or("クロス参照の件数が大きすぎます。")?;
        if count > limit {
            return Err("データ照合の件数が上限を超えました。".into());
        }
    }
    Ok(count)
}

/// Cardinality is checked before any combination is emitted. No Cartesian matrix
/// is materialised. For Cross, the last port varies fastest (NODES policy).
pub struct ItemMatches<'a> {
    lists: Vec<ItemLane<'a>>,
    mode: MatchMode,
    next: usize,
    count: usize,
}

struct ItemLane<'a> {
    values: &'a [Value],
    index: usize,
}
impl<'a> ItemMatches<'a> {
    pub fn new(lists: &[&'a [Value]], mode: MatchMode, remaining: usize) -> Result<Self, String> {
        if lists.len() > 64 {
            return Err("入力数の上限を超えました。".into());
        }
        let count = if lists.is_empty() || lists.iter().any(|l| l.is_empty()) {
            0
        } else {
            match mode {
                MatchMode::Longest => lists.iter().map(|l| l.len()).max().unwrap_or(0),
                MatchMode::Shortest => lists.iter().map(|l| l.len()).min().unwrap_or(0),
                MatchMode::Cross => cross_cardinality(lists, remaining)?,
            }
        };
        if count > remaining.min(MAX_ITEMS) {
            return Err("データ照合の件数が上限を超えました。".into());
        }
        Ok(Self {
            lists: lists
                .iter()
                .map(|&values| ItemLane { values, index: 0 })
                .collect(),
            mode,
            next: 0,
            count,
        })
    }
    pub fn cardinality(&self) -> usize {
        self.count
    }
}
impl<'a> ItemMatches<'a> {
    /// Fill a caller-owned buffer, reusing its capacity across combinations.
    /// Returns false and clears the buffer when exhausted.
    pub fn next_into(&mut self, args: &mut Vec<&'a Value>) -> bool {
        args.clear();
        if self.next >= self.count {
            return false;
        }
        let index = self.next;
        self.next += 1;
        match self.mode {
            MatchMode::Cross => {
                // The mixed-radix cursor has the same order as decoding the
                // tuple number: the last input varies fastest. Reuse a
                // caller's buffer even when it is different from last time.
                args.extend(self.lists.iter().map(|lane| &lane.values[lane.index]));
                if self.next < self.count {
                    for lane in self.lists.iter_mut().rev() {
                        lane.index += 1;
                        if lane.index < lane.values.len() {
                            break;
                        }
                        lane.index = 0;
                    }
                }
            }
            MatchMode::Shortest => {
                args.extend(self.lists.iter().map(|lane| &lane.values[index]));
            }
            MatchMode::Longest => {
                args.extend(
                    self.lists
                        .iter()
                        .map(|lane| &lane.values[index.min(lane.values.len() - 1)]),
                );
            }
        }
        true
    }
}

impl<'a> Iterator for ItemMatches<'a> {
    type Item = Vec<&'a Value>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.count {
            return None;
        }
        let mut args = Vec::with_capacity(self.lists.len());
        self.next_into(&mut args).then_some(args)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.count - self.next;
        (remaining, Some(remaining))
    }
}
impl ExactSizeIterator for ItemMatches<'_> {}
impl std::iter::FusedIterator for ItemMatches<'_> {}

/// Return one tree per input, preserving the same matched paths and item indices.
/// The existing Cross Reference API retains its original behavior.
pub fn cross_reference(inputs: &[Tree]) -> Result<Vec<Tree>, String> {
    match_reference(inputs, MatchMode::Cross, &|| false)
}

/// Expand input streams using the same ordinal branch matching and item
/// matching as graph evaluation. This is a NODES policy, not a GH oracle.
/// Empty matched lists produce explicit empty output branches on every stream.
/// All output streams share the combination and aggregate-weight budgets.
/// Cancellation discards the entire result rather than returning partial trees.
pub fn match_reference(
    inputs: &[Tree],
    mode: MatchMode,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Tree>, String> {
    match_reference_with_topology(inputs, mode, cancel, false)
}

/// Explicit opt-in to the documented GH1 all-item master-path policy. The
/// existing ordinal NODES policy remains the default for backward compatibility.
pub fn match_reference_gh1_items(
    inputs: &[Tree],
    mode: MatchMode,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Tree>, String> {
    match_reference_with_topology(inputs, mode, cancel, true)
}

fn match_reference_with_topology(
    inputs: &[Tree],
    mode: MatchMode,
    cancel: &dyn Fn() -> bool,
    gh1_item_topology: bool,
) -> Result<Vec<Tree>, String> {
    if inputs.len() > 64 {
        return Err("入力数の上限を超えました。".into());
    }
    let mut builders: Vec<Builder> = inputs.iter().map(|_| Builder::default()).collect();
    let mut total_weight = 0usize;
    let mut remaining = MAX_ITEMS;
    check_reference_cancel(cancel)?;
    // Consume one alignment at a time so cancellation or a rejected first
    // branch never builds the full matrix of borrowed branch references.
    let inputs: Vec<_> = inputs.iter().collect();
    let branches = branch_matches_with_topology(&inputs, gh1_item_topology)?;
    // A later Cross branch may exceed the shared budget even if each preceding
    // branch fits. Check all matched branches before cloning any output values.
    // Single-branch Cross already has the complete preflight in the loop below.
    if mode == MatchMode::Cross && branches.size_hint().0 > 1 {
        preflight_cross_reference(
            branch_matches_with_topology(&inputs, gh1_item_topology)?,
            inputs.len(),
            cancel,
        )?;
    }
    for m in branches {
        check_reference_cancel(cancel)?;
        let mut matches = ItemMatches::new(&m.lists, mode, remaining)?;
        let cardinality = matches.cardinality();
        remaining -= cardinality;
        // Reject this branch before expanding repeated geometry or tuples.
        // Every stream has the same paths and cardinality, but different weights.
        for (builder, list) in builders.iter_mut().zip(&m.lists) {
            let weight =
                (m.path.len() + 1).saturating_add(reference_weight(list, mode, cardinality));
            if builder.weight.saturating_add(weight) > MAX_TOTAL_WEIGHT / 2 {
                return Err("データツリーが容量の上限を超えました。".into());
            }
            builder.weight = builder.weight.saturating_add(weight);
            builder.items += cardinality;
            total_weight = total_weight.saturating_add(weight);
            if total_weight > MAX_TOTAL_WEIGHT {
                return Err(match mode {
                    MatchMode::Cross => "クロス参照が大きすぎます。".into(),
                    _ => "データ照合が大きすぎます。".into(),
                });
            }
        }
        // Each matched output path is unique and already validated. The item
        // and weight budgets above cover the complete branch in every stream.
        // Allocate each destination list once, and do not repeat path lookups
        // or geometry-weight accounting for every cloned value.
        let mut branches: Vec<Vec<Value>> = builders
            .iter()
            .map(|_| Vec::with_capacity(cardinality))
            .collect();
        let mut args = Vec::with_capacity(m.lists.len());
        while matches.next_into(&mut args) {
            check_reference_cancel(cancel)?;
            for (branch, v) in branches.iter_mut().zip(args.iter().copied()) {
                branch.push(v.clone());
            }
        }
        for (builder, branch) in builders.iter_mut().zip(branches) {
            builder.insert_new(m.path.clone(), branch);
        }
    }
    check_reference_cancel(cancel)?;
    Ok(builders.into_iter().map(Builder::finish).collect())
}

/// Cross-only, bounded-memory preflight: retain one counter per output stream
/// and the current borrowed branch, not the Cartesian product or a branch plan.
fn preflight_cross_reference(
    branches: BranchMatches<'_>,
    streams: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut remaining = MAX_ITEMS;
    let mut stream_weights = vec![0usize; streams];
    let mut total_weight = 0usize;
    for m in branches {
        check_reference_cancel(cancel)?;
        let cardinality = cross_cardinality(&m.lists, remaining)?;
        remaining -= cardinality;
        for (stream_weight, list) in stream_weights.iter_mut().zip(&m.lists) {
            let weight = (m.path.len() + 1).saturating_add(reference_weight(
                list,
                MatchMode::Cross,
                cardinality,
            ));
            *stream_weight = stream_weight.saturating_add(weight);
            if *stream_weight > MAX_TOTAL_WEIGHT / 2 {
                return Err("データツリーが容量の上限を超えました。".into());
            }
            total_weight = total_weight.saturating_add(weight);
            if total_weight > MAX_TOTAL_WEIGHT {
                return Err("クロス参照が大きすぎます。".into());
            }
        }
    }
    Ok(())
}

/// Logical item weight of one expanded stream without enumerating tuples.
/// For Cross, every original item occurs cardinality / list.len() times.
fn reference_weight(list: &[Value], mode: MatchMode, cardinality: usize) -> usize {
    if cardinality == 0 || list.is_empty() {
        return 0;
    }
    let sum = list
        .iter()
        .take(cardinality)
        .fold(0usize, |sum, value| sum.saturating_add(value.weight()));
    match mode {
        MatchMode::Shortest => sum,
        MatchMode::Longest => sum.saturating_add(
            list.last()
                .map_or(0, Value::weight)
                .saturating_mul(cardinality.saturating_sub(list.len())),
        ),
        MatchMode::Cross => sum.saturating_mul(cardinality / list.len()),
    }
}

fn check_reference_cancel(cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if cancel() {
        return Err("データ照合を中断しました。".into());
    }
    Ok(())
}

#[path = "path_mapper.rs"]
mod path_mapper_impl;

/// Apply the existing Path Mapper node's bounded lexical mapping language.
pub fn path_mapper(tree: &Tree, rule: &str) -> Result<Tree, String> {
    path_mapper_impl::map(tree, rule)
}

/// Partition every branch into consecutive chunks, retaining empty branches.
/// Child indices advance in chunk order, skipping existing empty child paths
/// in mixed-depth trees so that a chunk cannot fill a preserved empty branch.
pub fn partition(tree: &Tree, size: usize) -> Result<Tree, String> {
    validate_topology(tree)?;
    if size == 0 {
        return Err("分割サイズは 1 以上です。".into());
    }
    let mut b = Builder::default();
    let mut scratch = [0; MAX_DEPTH + 1];
    for (p, v) in &tree.branches {
        if v.is_empty() {
            b.append(p, &[])?;
            continue;
        }
        // At most MAX_ITEMS chunks and MAX_ITEMS existing branch keys
        // can advance this counter, well within the valid path-index range.
        let mut index = 0u32;
        let last = p.len();
        let path = &mut scratch[..=last];
        path[..last].copy_from_slice(p);
        path[last] = 0;
        for chunk in v.chunks(size) {
            while tree.branches.get(&*path).is_some_and(Vec::is_empty) {
                index += 1;
                path[last] = index;
            }
            b.append(path, chunk)?;
            index += 1;
            path[last] = index;
        }
    }
    Ok(b.finish())
}

/// Two outputs are separate, not flattened or encoded as magical values.
pub fn split_list(list: &[Value], index: usize) -> (&[Value], &[Value]) {
    list.split_at(index.min(list.len()))
}
pub fn dispatch(list: &[Value], pattern: &[bool]) -> Result<(Vec<Value>, Vec<Value>), String> {
    if pattern.is_empty() {
        return Err("パターンが空です。".into());
    }
    if list.len() > MAX_ITEMS {
        return Err("リストが長すぎます。".into());
    }
    // Count both output sizes during the existing weight preflight.
    // No additional pass over the values or unused pattern suffix is needed.
    let mut yes_count = 0;
    let weight = list
        .iter()
        .zip(pattern.iter().cycle())
        .fold(0usize, |sum, (value, &selected)| {
            yes_count += usize::from(selected);
            sum.saturating_add(value.weight())
        });
    if weight > MAX_TOTAL_WEIGHT / 2 {
        return Err("リストの容量が上限を超えました。".into());
    }
    let mut yes = Vec::with_capacity(yes_count);
    let mut no = Vec::with_capacity(list.len() - yes_count);
    for (v, &selected) in list.iter().zip(pattern.iter().cycle()) {
        if selected {
            yes.push(v.clone());
        } else {
            no.push(v.clone());
        }
    }
    Ok((yes, no))
}

#[cfg(test)]
mod reference_stream_tests {
    use super::*;

    fn values(items: &[f64]) -> Vec<Value> {
        items.iter().copied().map(Value::Number).collect()
    }

    #[test]
    fn cross_cardinality_respects_limit_and_trailing_empty_lane() {
        let pair = values(&[1., 2.]);
        let mut lanes = vec![pair.as_slice(); usize::BITS as usize];
        assert!(ItemMatches::new(&lanes, MatchMode::Cross, MAX_ITEMS).is_err());
        *lanes.last_mut().unwrap() = &[];
        assert_eq!(
            ItemMatches::new(&lanes, MatchMode::Cross, 0)
                .unwrap()
                .cardinality(),
            0
        );

        let half = vec![Value::Number(3.); MAX_ITEMS / 2];
        let lanes = [half.as_slice(), pair.as_slice()];
        assert_eq!(
            ItemMatches::new(&lanes, MatchMode::Cross, MAX_ITEMS)
                .unwrap()
                .cardinality(),
            MAX_ITEMS
        );
        assert!(ItemMatches::new(&lanes, MatchMode::Cross, MAX_ITEMS - 1).is_err());
        assert!(ItemMatches::new(&lanes, MatchMode::Cross, 0).is_err());
    }

    #[test]
    fn cross_reference_rejects_late_combination_limit_without_expanding_prefix() {
        use std::cell::Cell;

        let mut inputs = [
            Tree {
                branches: [
                    (vec![0], vec![Value::Number(1.); MAX_ITEMS / 4]),
                    (vec![3], vec![Value::Number(2.); MAX_ITEMS / 4 + 1]),
                ]
                .into(),
            },
            Tree {
                branches: [(vec![9], values(&[10., 20.]))].into(),
            },
        ];
        let calls = Cell::new(0);
        let error = match_reference(&inputs, MatchMode::Cross, &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap_err();
        assert_eq!(error, "データ照合の件数が上限を超えました。");
        // Cancellation is polled per emitted tuple; the rejected prefix must
        // never enter that loop, despite having thousands of valid tuples.
        assert!(calls.get() <= 4, "unexpected tuple expansion");

        assert!(
            inputs[0]
                .branches
                .get_mut(&[3][..])
                .unwrap()
                .pop()
                .is_some()
        );
        let aligned = cross_reference(&inputs).unwrap();
        assert_eq!(aligned[0].item_count(), MAX_ITEMS);
        assert_eq!(aligned[1].item_count(), MAX_ITEMS);
        assert_eq!(
            aligned[1].branches[&vec![0]][..4],
            values(&[10., 20., 10., 20.])
        );
        assert_eq!(aligned[0].branches[&vec![3]][0], Value::Number(2.));

        calls.set(0);
        let error = match_reference(&inputs, MatchMode::Cross, &|| {
            calls.set(calls.get() + 1);
            calls.get() == 2
        })
        .unwrap_err();
        assert_eq!(error, "データ照合を中断しました。");
    }

    #[test]
    fn cross_reference_rejects_late_weight_limits_without_expanding_prefix() {
        use crate::model::Curve;
        use std::cell::Cell;
        use std::sync::Arc;

        let shape = Tree::single(Value::Curve(Arc::new(Curve {
            points: vec![[0.; 3]; 1_000],
            ..Curve::default()
        })));
        for (mut inputs, first, second, expected) in [
            (
                vec![shape.clone()],
                1_000,
                500,
                "データツリーが容量の上限を超えました。",
            ),
            (
                vec![shape.clone(), shape.clone(), shape],
                600,
                500,
                "クロス参照が大きすぎます。",
            ),
        ] {
            inputs.push(Tree {
                branches: [
                    (vec![0], vec![Value::Number(1.); first]),
                    (vec![3], vec![Value::Number(2.); second]),
                ]
                .into(),
            });
            let calls = Cell::new(0);
            let error = match_reference(&inputs, MatchMode::Cross, &|| {
                calls.set(calls.get() + 1);
                false
            })
            .unwrap_err();
            assert_eq!(error, expected);
            assert!(calls.get() <= 4, "unexpected tuple expansion");
        }
    }

    #[test]
    fn realignment_repeats_final_branch_and_keeps_explicit_empty_paths() {
        let a = Tree {
            branches: [
                (vec![2], values(&[1., 2.])),
                (vec![3, 4], vec![]),
                (vec![8, 0], values(&[3.])),
            ]
            .into(),
        };
        let b = Tree {
            branches: [(vec![0], values(&[10.])), (vec![9], values(&[20., 30.]))].into(),
        };

        for (mode, last_a, last_b) in [
            (MatchMode::Shortest, &[3.][..], &[20.][..]),
            (MatchMode::Longest, &[3., 3.][..], &[20., 30.][..]),
            (MatchMode::Cross, &[3., 3.][..], &[20., 30.][..]),
        ] {
            let aligned = match_reference(&[a.clone(), b.clone()], mode, &|| false).unwrap();
            assert_eq!(
                aligned[0].branches.keys().collect::<Vec<_>>(),
                a.branches.keys().collect::<Vec<_>>()
            );
            assert_eq!(aligned[0].branches[&vec![3, 4]], vec![]);
            assert_eq!(aligned[1].branches[&vec![3, 4]], vec![]);
            assert_eq!(aligned[0].branches[&vec![8, 0]], values(last_a));
            assert_eq!(aligned[1].branches[&vec![8, 0]], values(last_b));
        }
    }
}

#[cfg(test)]
mod tree_compatibility_tests {
    use super::*;

    fn values(items: &[f64]) -> Vec<Value> {
        items.iter().copied().map(Value::Number).collect()
    }

    #[test]
    fn gh1_documented_deepest_master_extension_is_opt_in() {
        let a = Tree {
            branches: [
                (vec![0, 0], values(&[1.])),
                (vec![0, 1], values(&[2.])),
                (vec![0, 2], values(&[3.])),
            ]
            .into(),
        };
        let b = Tree {
            branches: [(vec![0, 1, 0], values(&[10.]))].into(),
        };
        let inputs = [a, b];
        let legacy = match_reference(&inputs, MatchMode::Longest, &|| false).unwrap();
        assert_eq!(
            legacy[0].branches.keys().cloned().collect::<Vec<_>>(),
            vec![vec![0, 0], vec![0, 1], vec![0, 2]]
        );
        let aligned = match_reference_gh1_items(&inputs, MatchMode::Longest, &|| false).unwrap();
        assert_eq!(
            aligned[0].branches,
            BTreeMap::from([
                (vec![0, 1, 0], values(&[1.])),
                (vec![0, 1, 1], values(&[2.])),
                (vec![0, 1, 2], values(&[3.])),
            ])
        );
        assert!(aligned[1].branches.values().all(|v| v == &values(&[10.])));
    }

    #[test]
    fn gh1_extension_rejects_path_overflow_before_expansion() {
        let a = Tree {
            branches: [(vec![0], vec![]), (vec![1], vec![])].into(),
        };
        let b = Tree {
            branches: [(vec![2, i32::MAX as u32], vec![])].into(),
        };
        assert!(match_branches_gh1_items(&[a, b]).is_err());
    }

    #[test]
    fn flatten_to_preserves_sorted_items_and_validates_destination() {
        let tree = Tree {
            branches: [
                (vec![0, 2], values(&[1., 2.])),
                (vec![7], vec![]),
                (vec![9, 8], values(&[3.])),
            ]
            .into(),
        };
        assert_eq!(
            flatten_to(&tree, &[4, 9]).unwrap().branches,
            BTreeMap::from([(vec![4, 9], values(&[1., 2., 3.]))])
        );
        assert_eq!(flatten(&tree).unwrap(), flatten_to(&tree, &[0]).unwrap());
        assert!(flatten_to(&tree, &[]).is_err());
        assert!(flatten_to(&tree, &[u32::MAX]).is_err());
        assert_eq!(
            flatten_to(&Tree::default(), &[5]).unwrap().branches,
            BTreeMap::from([(vec![5], vec![])])
        );
    }

    // Exhaustive small-list oracle, independent of ItemMatches' index arithmetic.
    #[test]
    fn expanded_streams_match_independent_nested_loop_oracle() {
        for a in 0..=4usize {
            for b in 0..=4usize {
                for c in 0..=4usize {
                    let lengths = [a, b, c];
                    let inputs: Vec<Tree> = lengths
                        .iter()
                        .enumerate()
                        .map(|(port, &n)| Tree {
                            branches: [(
                                vec![7],
                                (0..n)
                                    .map(|i| Value::Number((100 * port + i) as f64))
                                    .collect(),
                            )]
                            .into(),
                        })
                        .collect();
                    for mode in [MatchMode::Shortest, MatchMode::Longest, MatchMode::Cross] {
                        let mut expected = [Vec::new(), Vec::new(), Vec::new()];
                        let mut emit = |indices: [usize; 3]| {
                            for (port, index) in indices.into_iter().enumerate() {
                                expected[port].push(Value::Number((100 * port + index) as f64));
                            }
                        };
                        if a > 0 && b > 0 && c > 0 {
                            match mode {
                                MatchMode::Cross => {
                                    for i in 0..a {
                                        for j in 0..b {
                                            for k in 0..c {
                                                emit([i, j, k]);
                                            }
                                        }
                                    }
                                }
                                MatchMode::Shortest | MatchMode::Longest => {
                                    let count = if mode == MatchMode::Shortest {
                                        a.min(b).min(c)
                                    } else {
                                        a.max(b).max(c)
                                    };
                                    for i in 0..count {
                                        emit([i.min(a - 1), i.min(b - 1), i.min(c - 1)]);
                                    }
                                }
                            }
                        }
                        let actual = match_reference(&inputs, mode, &|| false).unwrap();
                        for (port, output) in actual.iter().enumerate() {
                            assert_eq!(output.branches[&vec![7]], expected[port]);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn item_iterator_reports_remaining_cardinality() {
        let a = values(&[1., 2.]);
        let b = values(&[3., 4., 5.]);
        let mut matches = ItemMatches::new(&[&a, &b], MatchMode::Cross, 6).unwrap();
        for remaining in (1..=6).rev() {
            assert_eq!(matches.len(), remaining);
            assert!(matches.next().is_some());
        }
        assert_eq!(matches.len(), 0);
        assert!(matches.next().is_none());
        assert!(matches.next().is_none());
    }

    /// cargo test --release --lib reference_stream_benchmark -- --ignored --nocapture
    #[test]
    #[ignore = "manual timing; run in release mode"]
    fn reference_stream_benchmark() {
        let a = Tree {
            branches: [(
                vec![0],
                (0..128).map(|i| Value::Number(f64::from(i))).collect(),
            )]
            .into(),
        };
        let b = a.clone();
        let inputs = [a, b];
        let start = std::time::Instant::now();
        for _ in 0..25 {
            let output =
                match_reference(std::hint::black_box(&inputs), MatchMode::Cross, &|| false)
                    .unwrap();
            assert_eq!(output[0].item_count(), 128 * 128);
            std::hint::black_box(output);
        }
        eprintln!("25 expansions, 819200 output items: {:?}", start.elapsed());
    }
}

#[cfg(test)]
mod reparameterize_tests {
    use super::*;
    use crate::curve_geometry::{CurveGeometry, NurbsCurve};
    use crate::model::Curve;
    use std::sync::Arc;

    fn curve_value(geometry: Option<CurveGeometry>) -> Value {
        Value::Curve(Arc::new(Curve {
            points: Vec::new(),
            closed: false,
            geometry,
        }))
    }

    #[test]
    fn reparameterize_gives_curves_a_unit_domain_and_keeps_direction() {
        let bezier = NurbsCurve::bezier(vec![[0., 0., 0.], [1., 0., 0.], [2., 1., 0.]]).unwrap();
        let reversed = CurveGeometry::nurbs(bezier).reversed();
        let tree = Tree::single(curve_value(Some(reversed)));
        let out = apply_transform(&tree, PortTransform::Reparameterize).unwrap();
        match out.branches.values().next().and_then(|v| v.first()) {
            Some(Value::Curve(c)) => {
                assert_eq!(c.geometry.as_ref().map(|g| g.domain()), Some([1., 0.]));
            }
            other => panic!("expected a curve, got {other:?}"),
        }
    }

    #[test]
    fn reparameterize_preserves_precise_trimmed_profile_in_both_directions() {
        let points = vec![
            [-5., -5., 0.],
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 0.],
            [0., 2., 0.],
            [0., 0., 0.],
            [-5., 0., 0.],
        ];
        let native = NurbsCurve::new(
            1,
            points.clone(),
            vec![1.; 7],
            vec![0., 0., 0.25, 0.375, 0.5, 0.625, 0.75, 1., 1.],
        )
        .unwrap();
        for (old, expected) in [([0.25, 0.75], [0., 1.]), ([0.75, 0.25], [1., 0.])] {
            let input = Tree::single(Value::Curve(Arc::new(Curve {
                points: points[1..6].to_vec(),
                closed: false,
                geometry: Some(CurveGeometry::nurbs_on_interval(native.clone(), old).unwrap()),
            })));
            let out = apply_transform(&input, PortTransform::Reparameterize).unwrap();
            let Value::Curve(curve) = &out.branches[&vec![0]][0] else {
                panic!("expected normalized NURBS");
            };
            assert_eq!(curve.geometry.as_ref().unwrap().domain(), expected);
            let face = crate::kernel_ops::planar_patch(curve, &|| false).unwrap();
            let area = crate::kernel_ops::exact_area(&face, &|| false).unwrap();
            assert!((area - 4.).abs() < 1e-11);
        }
    }

    #[test]
    fn reparameterize_far_clock_bakes_and_reopens_without_switching_evaluator() {
        use crate::model::{Graph, NodeKind};

        let a = 2_f64.powi(52);
        let b = a + 1.;
        let basis = NurbsCurve::new(
            1,
            vec![[10., 0., 0.], [11., 0., 0.]],
            vec![1.; 2],
            vec![a, a, b, b],
        )
        .unwrap();
        let input = Tree::single(curve_value(Some(CurveGeometry::nurbs(basis))));
        let out = apply_transform(&input, PortTransform::Reparameterize).unwrap();
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Circle, [0., 0.]).unwrap();
        graph.bake_node(id, &out).unwrap();
        let data = &graph.node(id).unwrap().baked.as_ref().unwrap().data;
        let reopened = crate::baked::decode_tree(data, &|| false).unwrap();
        for t in [&out, &reopened] {
            let Value::Curve(curve) = &t.branches[&vec![0]][0] else {
                panic!("expected normalized NURBS");
            };
            let g = curve.geometry.as_ref().unwrap();
            assert_eq!(g.domain(), [0., 1.]);
            assert_eq!(g.point(0.5).unwrap(), [10.5, 0., 0.]);
        }
    }

    #[test]
    fn reparameterize_rejects_loss_of_a_distinct_native_knot() {
        let basis = NurbsCurve::new(
            2,
            vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [2., 1., 0.],
                [3., 1., 0.],
                [4., 0., 0.],
            ],
            vec![1.; 5],
            vec![-1., -1., -1., 0., 2_f64.powi(-55), 1., 1., 1.],
        )
        .unwrap();
        let input = Tree::single(curve_value(Some(CurveGeometry::nurbs(basis))));
        let before = input.clone();
        let error = apply_transform(&input, PortTransform::Reparameterize).unwrap_err();
        assert!(error.contains("項目 1"), "{error}");
        assert_eq!(input, before);
    }

    #[test]
    fn reparameterize_rejects_an_overflowing_outer_knot_span() {
        let m = f64::from_bits(0x7fd8_0000_0000_0000);
        let knots = vec![-m, -m, 0., m, m, m];
        let basis = NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [1., 0., 0.], [2., 0., 0.]],
            vec![1.; 3],
            knots,
        )
        .unwrap();
        let original = CurveGeometry::nurbs_on_interval(basis, [0., 0.5]).unwrap();
        assert!(original.unit_domain().is_err());
    }

    #[test]
    fn reparameterize_rejects_unusable_derivative_controls_after_remap() {
        let a = 2_f64.powi(-1020);
        let b = 2_f64.powi(20);
        let basis = NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [2_f64.powi(-30), 0., 0.], [1., 0., 0.]],
            vec![1.; 3],
            vec![0., 0., a, b, b],
        )
        .unwrap();
        let original = CurveGeometry::nurbs(basis);
        assert_eq!(original.tangent(0.).unwrap(), [1., 0., 0.]);
        // This would map the first positive span to an exact subnormal.
        // The existing first-control evaluator cannot compute its reciprocal.
        assert!(original.unit_domain().is_err());
    }

    #[test]
    fn reparameterize_only_accepts_unchanged_unit_helix_intervals() {
        let helix = CurveGeometry::helix(
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 2.],
            2.,
            -0.25,
        )
        .unwrap();
        for curve in [helix.clone(), helix.reversed()] {
            let input = Tree::single(curve_value(Some(curve)));
            assert_eq!(
                apply_transform(&input, PortTransform::Reparameterize).unwrap(),
                input
            );
        }
        let trimmed = helix.subcurve(0.25, 0.75).unwrap();
        assert!(trimmed.unit_domain().is_err());
    }

    #[test]
    fn reparameterize_shares_repeated_rebuilt_curve_values() {
        let basis = NurbsCurve::new(
            1,
            vec![[0., 0., 0.], [2., 0., 0.]],
            vec![1.; 2],
            vec![2., 2., 6., 6.],
        )
        .unwrap();
        let curve = curve_value(Some(CurveGeometry::nurbs(basis)));
        let mut t = Tree::single(curve.clone());
        t.branches.insert(vec![1], vec![curve]);
        let out = apply_transform(&t, PortTransform::Reparameterize).unwrap();
        let (Value::Curve(first), Value::Curve(second)) =
            (&out.branches[&vec![0]][0], &out.branches[&vec![1]][0])
        else {
            panic!("expected normalized NURBS");
        };
        assert!(Arc::ptr_eq(first, second));
    }

    #[test]
    fn reparameterize_refreshes_a_stale_preview_for_a_coarse_native_clock() {
        let lo = 2_f64.powi(52);
        let hi = lo + 1.;
        let basis = NurbsCurve::new(
            2,
            vec![[0., 0., 0.], [10., 20., 0.], [20., 0., 0.]],
            vec![1.; 3],
            vec![lo, lo, lo, hi, hi, hi],
        )
        .unwrap();
        let geometry = CurveGeometry::nurbs(basis);
        let center = [10., 10., 0.];
        assert!(geometry.preview(4, &|| false).unwrap().contains(&center));
        // Files saved before the unit chart could cache only the endpoints,
        // even though the stored exact curve bends between them.
        let old_points = vec![[0., 0., 0.], [20., 0., 0.]];
        let source = Tree::single(Value::Curve(Arc::new(Curve {
            points: old_points.clone(),
            closed: false,
            geometry: Some(geometry),
        })));
        let out = apply_transform(&source, PortTransform::Reparameterize).unwrap();
        let Value::Curve(c) = &out.branches[&vec![0]][0] else {
            panic!("expected remapped curve");
        };
        assert_eq!(c.geometry.as_ref().unwrap().point(0.5).unwrap(), center);
        assert!(c.points.contains(&center));
        let Value::Curve(original) = &source.branches[&vec![0]][0] else {
            panic!("expected original");
        };
        assert_eq!(original.points, old_points);
    }

    #[test]
    fn reparameterize_refuses_preview_budget_overflow_without_editing_source() {
        let a = 2_f64.powi(52);
        let b = a + 1.;
        let g = CurveGeometry::nurbs(
            NurbsCurve::new(
                2,
                vec![[0., 0., 0.], [10., 20., 0.], [20., 0., 0.]],
                vec![1.; 3],
                vec![a, a, a, b, b, b],
            )
            .unwrap(),
        );
        let points = g.preview(256, &|| false).unwrap();
        let items = (0..80)
            .map(|_| {
                Value::Curve(Arc::new(Curve {
                    points: points.clone(),
                    closed: false,
                    geometry: Some(g.clone()),
                }))
            })
            .collect();
        let input = Tree {
            branches: BTreeMap::from([(vec![0], items)]),
        };
        let before = input.clone();
        let error = apply_transform(&input, PortTransform::Reparameterize).unwrap_err();
        assert!(error.contains("表示を安全に更新できる上限"), "{error}");
        assert_eq!(input, before);
    }

    #[test]
    fn reparameterize_accepts_exact_non_power_of_two_rational_windows() {
        let points = (0..8).map(|i| [i as f64, (i % 3) as f64, 0.]).collect();
        let basis = NurbsCurve::new(
            2,
            points,
            vec![1., 0.75, 0.5, 0.875, 1., 1., 0.5, 1.],
            vec![
                100., 100., 100., 103., 104.5, 106., 107.5, 109., 112., 112., 112.,
            ],
        )
        .unwrap();
        for (source, exposed) in [([103., 109.], [0., 1.]), ([109., 103.], [1., 0.])] {
            let old = CurveGeometry::nurbs_on_interval(basis.clone(), source).unwrap();
            let new = old.unit_domain().unwrap();
            assert_eq!(new.domain(), exposed);
            assert_eq!(
                new.as_nurbs().unwrap().knots(),
                &[-0.5, -0.5, -0.5, 0., 0.25, 0.5, 0.75, 1., 1.5, 1.5, 1.5]
            );
            for i in 0..=8 {
                let u = f64::from(i) / 8.;
                let a = old.point(u).unwrap();
                let b = new.point(u).unwrap();
                assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12));
            }
        }
    }

    #[test]
    fn reparameterize_refuses_inexact_interior_knot_without_changing_the_tree() {
        let points = vec![[0., 0., 0.], [1., 1., 0.], [2., 1., 0.], [3., 0., 0.]];
        let basis = NurbsCurve::new(
            2,
            points.clone(),
            vec![1., 0.75, 0.5, 1.],
            vec![0., 0., 0., 1., 3., 3., 3.],
        )
        .unwrap();
        let source = Tree::single(Value::Curve(Arc::new(Curve {
            points,
            closed: false,
            geometry: Some(CurveGeometry::nurbs(basis)),
        })));
        let before = source.clone();
        let refused = apply_transform(&source, PortTransform::Reparameterize).unwrap_err();
        assert!(refused.contains("形状を保ったまま"));
        assert_eq!(source, before);
    }

    #[test]
    fn reparameterize_keeps_values_without_exact_geometry() {
        let tree = Tree::single(curve_value(None));
        let out = apply_transform(&tree, PortTransform::Reparameterize).unwrap();
        assert_eq!(out, tree);
        assert_eq!(
            PortTransform::from_number(5.),
            Ok(PortTransform::Reparameterize)
        );
    }
}

#[cfg(test)]
mod branch_storage_tests {
    use super::*;

    // The old multi-pass validation is an independent regression oracle.
    fn legacy_weight(tree: &Tree) -> Result<usize, String> {
        if tree.branches.len() > MAX_ITEMS || tree.item_count() > MAX_ITEMS {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        let weight = tree.weight();
        if weight > MAX_TOTAL_WEIGHT / 2 {
            return Err("データツリーが容量の上限を超えました。".into());
        }
        for path in tree.branches.keys() {
            validate_path(path)?;
        }
        Ok(weight)
    }

    #[test]
    fn borrowed_append_preserves_prefix_order_empty_branches_and_collisions() {
        let mut builder = Builder::default();
        let mut expected = BTreeMap::<Path, Vec<Value>>::new();
        for i in 0..4096u32 {
            let path = if i % 5 == 0 {
                vec![i % 7]
            } else {
                vec![i % 7, (i * 17) % 97]
            };
            let items = if i % 3 == 0 {
                Vec::new()
            } else {
                vec![Value::Number(f64::from(i)), Value::Number(-0.0)]
            };
            builder.append(&path, &items).unwrap();
            expected.entry(path).or_default().extend(items);
        }
        let tree = builder.finish();
        assert_eq!(tree.branches, expected);
        assert_eq!(validated_weight(&tree), legacy_weight(&tree));
        for (path, values) in &expected {
            assert_eq!(branch(&tree, path), Some(values.as_slice()));
            if let Some(Value::Number(n)) = item(&tree, path, 1) {
                assert_eq!(n.to_bits(), (-0.0f64).to_bits());
            }
        }
        assert!(branch(&tree, &[i32::MAX as u32]).is_none());

        let mut empty = Builder::default();
        empty.append(&[1, 2], &[]).unwrap();
        empty.append(&[1], &[]).unwrap();
        let tree = empty.finish();
        assert_eq!(branch(&tree, &[1]), Some(&[][..]));
        assert_eq!(branch(&tree, &[1, 2]), Some(&[][..]));
        assert_eq!(branch(&tree, &[1, 3]), None);
        assert_eq!(statistics(&tree), vec![(vec![1], 0), (vec![1, 2], 0)]);
    }

    #[test]
    fn failed_append_is_atomic_and_existing_branch_can_be_used_at_limit() {
        let mut builder = Builder::default();
        for i in 0..MAX_ITEMS {
            builder.append(&[i as u32], &[]).unwrap();
        }
        builder.append(&[0], &[Value::Number(1.0)]).unwrap();
        let weight = builder.weight;
        assert!(builder.append(&[MAX_ITEMS as u32], &[]).is_err());
        assert!(builder.append(&[], &[Value::Number(2.0)]).is_err());
        assert_eq!(builder.weight, weight);
        assert_eq!(builder.items, 1);
        assert_eq!(builder.len(), MAX_ITEMS);
        let tree = builder.finish();
        assert_eq!(tree.branches.len(), MAX_ITEMS);
        assert_eq!(branch(&tree, &[0]), Some([Value::Number(1.0)].as_slice()));

        let mut full = Builder::default();
        let items = vec![Value::Number(1.0); MAX_ITEMS];
        full.append(&[3], &items).unwrap();
        assert!(full.append(&[3], &[Value::Number(2.0)]).is_err());
        assert!(full.append(&[4], &[Value::Number(2.0)]).is_err());
        assert_eq!(full.items, MAX_ITEMS);
        assert_eq!(full.len(), 1);
        let full = full.finish();
        assert_eq!(full.branches.len(), 1);
        assert_eq!(branch(&full, &[3]), Some(items.as_slice()));
        assert_eq!(validated_weight(&full), legacy_weight(&full));

        let mut weighted = Builder {
            weight: MAX_TOTAL_WEIGHT / 2,
            ..Default::default()
        };
        assert!(weighted.append(&[5], &[]).is_err());
        assert_eq!(weighted.len(), 0);
        assert_eq!(weighted.weight, MAX_TOTAL_WEIGHT / 2);
        assert!(weighted.finish().branches.is_empty());
    }

    #[test]
    fn sorted_run_and_map_modes_match_a_map_oracle_in_every_order() {
        // Deterministic sequences: purely ascending, ascending with repeated
        // last keys, a late descending key, prefix/child mixtures and empties.
        let mut seed = 0x9e37_79b9_u32;
        let mut next = move |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed % n
        };
        for case in 0..64u32 {
            let mut builder = Builder::default();
            let mut expected = BTreeMap::<Path, Vec<Value>>::new();
            let mut cursor = 0u32;
            for step in 0..(64 + case * 8) {
                let path = match case % 4 {
                    0 => {
                        cursor += next(2);
                        vec![cursor]
                    }
                    1 => {
                        cursor += next(3);
                        if next(4) == 0 {
                            vec![cursor]
                        } else {
                            vec![cursor, next(3)]
                        }
                    }
                    2 => {
                        cursor += 1;
                        if step == 40 { vec![0] } else { vec![1, cursor] }
                    }
                    _ => vec![next(5), next(5)],
                };
                let items: Vec<Value> = (0..next(3))
                    .map(|i| Value::Number(f64::from(step * 3 + i)))
                    .collect();
                if case % 8 == 7 && !expected.contains_key(&path) {
                    builder.items += items.len();
                    builder.insert_new(path.clone(), items.clone());
                } else {
                    builder.append(&path, &items).unwrap();
                }
                expected.entry(path).or_default().extend(items);
                assert_eq!(builder.len(), expected.len());
            }
            assert_eq!(
                builder.items,
                expected.values().map(Vec::len).sum::<usize>()
            );
            assert_eq!(builder.finish().branches, expected, "case {case}");
        }
    }

    #[test]
    fn validation_preserves_error_precedence_and_boundary_paths() {
        let valid = Tree {
            branches: BTreeMap::from([
                (vec![0], vec![]),
                (vec![0, i32::MAX as u32], vec![Value::Number(2.0)]),
                (vec![3; MAX_DEPTH], vec![]),
            ]),
        };
        assert_eq!(validated_weight(&valid), legacy_weight(&valid));
        for path in [vec![], vec![0; MAX_DEPTH + 1], vec![u32::MAX]] {
            let invalid = Tree {
                branches: BTreeMap::from([(path, vec![])]),
            };
            assert_eq!(validated_weight(&invalid), legacy_weight(&invalid));
            assert!(validate_topology(&invalid).is_err());
        }
        let over_items = Tree {
            branches: BTreeMap::from([
                (vec![], vec![]),
                (vec![1], vec![Value::Number(0.0); MAX_ITEMS + 1]),
            ]),
        };
        assert_eq!(validated_weight(&over_items), legacy_weight(&over_items));
        let over_weight = Tree {
            branches: BTreeMap::from([(vec![], vec![]), (vec![1; MAX_TOTAL_WEIGHT / 2], vec![])]),
        };
        assert_eq!(validated_weight(&over_weight), legacy_weight(&over_weight));
    }

    #[test]
    fn path_formatting_matches_previous_join_for_all_boundary_shapes() {
        for path in [
            vec![],
            vec![0],
            vec![1, 2, 10, 123],
            vec![0, i32::MAX as u32, u32::MAX],
            vec![u32::MAX; MAX_DEPTH],
        ] {
            let legacy = format!(
                "{{{}}}",
                path.iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(";")
            );
            assert_eq!(path_text(&path), legacy);
        }
    }

    #[test]
    fn raw_map_lookup_and_order_at_one_hundred_thousand_branches() {
        // Direct storage supports this shape; validated graph operations still
        // intentionally reject it under the existing MAX_ITEMS safety budget.
        let tree = Tree {
            branches: (0..100_000u32)
                .rev()
                .map(|i| {
                    let values = if i % 3 == 0 {
                        vec![]
                    } else {
                        vec![Value::Number(f64::from(i))]
                    };
                    (vec![i / 100, i % 100], values)
                })
                .collect(),
        };
        for (i, (path, values)) in tree.branches.iter().enumerate() {
            let i = i as u32;
            assert_eq!(path.as_slice(), &[i / 100, i % 100]);
            assert_eq!(branch(&tree, path), Some(values.as_slice()));
            if i.is_multiple_of(3) {
                assert!(item(&tree, path, 0).is_none());
            } else {
                assert_eq!(item(&tree, path, 0), Some(&Value::Number(f64::from(i))));
            }
        }
        assert!(branch(&tree, &[1000, 0]).is_none());
        assert!(validate_topology(&tree).is_err());
    }
}

#[cfg(test)]
mod legacy_exact_path_tests {
    use super::*;
    use std::borrow::Cow;

    #[test]
    fn mismatched_multi_branch_inputs_keep_exact_paths_and_missing_values() {
        let source = Tree {
            branches: BTreeMap::from([
                (vec![2, 7], vec![Value::Number(20.)]),
                (vec![9], vec![Value::Number(50.)]),
            ]),
        };
        let indices = Tree {
            branches: BTreeMap::from([
                (vec![2, 7], vec![Value::Number(1.)]),
                (vec![10], vec![Value::Number(2.)]),
            ]),
        };
        let wrap = Tree::single(Value::Number(0.));
        let inputs = [
            Cow::Borrowed(&source),
            Cow::Borrowed(&indices),
            Cow::Borrowed(&wrap),
        ];
        let mut matched = legacy_branch_matches(&inputs);
        let first = matched.next().unwrap();
        assert_eq!(first.path, vec![2, 7]);
        assert_eq!(
            first.lists,
            vec![
                &[Value::Number(20.)][..],
                &[Value::Number(1.)][..],
                &[Value::Number(0.)][..],
            ]
        );
        let missing_index = matched.next().unwrap();
        assert_eq!(missing_index.path, vec![9]);
        assert_eq!(missing_index.lists[0], &[Value::Number(50.)]);
        assert!(missing_index.lists[1].is_empty());
        assert_eq!(missing_index.lists[2], &[Value::Number(0.)]);
        let missing_list = matched.next().unwrap();
        assert_eq!(missing_list.path, vec![10]);
        assert!(missing_list.lists[0].is_empty());
        assert_eq!(missing_list.lists[1], &[Value::Number(2.)]);
        assert!(matched.next().is_none());
    }

    #[test]
    fn single_non_root_branch_broadcasts_root_scalar_without_creating_root() {
        let lone = Tree {
            branches: BTreeMap::from([(vec![9], vec![])]),
        };
        let scalar = Tree::single(Value::Number(2.));
        let input = [Cow::Borrowed(&lone), Cow::Borrowed(&scalar)];
        let matched: Vec<_> = legacy_branch_matches(&input).collect();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].path, vec![9]);
        assert!(matched[0].lists[0].is_empty());
        assert_eq!(matched[0].lists[1], &[Value::Number(2.)]);
    }
}
