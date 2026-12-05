//! Bounded, deterministic data-tree operations independent of geometry.
//! GH1-inspired matching; see docs/DATA_TREE_ENGINE.md for deliberate differences.
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::collections::{BTreeMap, btree_map};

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
    format!(
        "{{{}}}",
        path.iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(";")
    )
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
#[derive(Default)]
struct Builder {
    tree: Tree,
    items: usize,
    weight: usize,
}
impl Builder {
    fn append(&mut self, path: &[u32], items: &[Value]) -> Result<(), String> {
        validate_path(path)?;
        let new = !self.tree.branches.contains_key(path);
        if new && self.tree.branches.len() >= MAX_ITEMS {
            return Err("枝数の上限を超えました。".into());
        }
        let count = self
            .items
            .checked_add(items.len())
            .ok_or("要素数のオーバーフロー")?;
        let mut weight = self.weight;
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
        if let Some(branch) = self.tree.branches.get_mut(path) {
            branch.extend_from_slice(items);
        } else {
            self.tree.branches.insert(path.to_vec(), items.to_vec());
        }
        self.items = count;
        self.weight = weight;
        Ok(())
    }
    fn finish(self) -> Tree {
        self.tree
    }
}

pub fn flatten(tree: &Tree) -> Result<Tree, String> {
    let weight = validated_weight(tree)?;
    check_repack_weight(tree, weight, 2)?;
    let mut values = Vec::with_capacity(tree.item_count());
    for branch in tree.branches.values() {
        values.extend_from_slice(branch);
    }
    Ok(Tree {
        branches: BTreeMap::from([(vec![0], values)]),
    })
}

pub fn graft(tree: &Tree) -> Result<Tree, String> {
    validate_topology(tree)?;
    let mut b = Builder::default();
    for (path, values) in &tree.branches {
        // NODES deliberately retains explicit empty branches.
        if values.is_empty() {
            b.append(path, &[])?;
        }
        for (i, value) in values.iter().enumerate() {
            let mut p = path.clone();
            p.push(u32::try_from(i).map_err(|_| "枝番号が大きすぎます。")?);
            // Mixed-depth paths can collide: append, never overwrite.
            b.append(&p, std::slice::from_ref(value))?;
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
    // Equal-depth paths: remove all invariant columns. Mixed-depth paths:
    // remove only a shared prefix, retaining at least one index per path.
    let min_depth = tree.branches.keys().map(Vec::len).min().unwrap_or(1);
    let same_depth = tree.branches.keys().all(|p| p.len() == first.len());
    if same_depth {
        let keep: Vec<_> = (0..first.len())
            .filter(|&i| tree.branches.keys().any(|p| p[i] != first[i]))
            .collect();
        remap_paths(tree, |p| Ok(keep.iter().map(|&i| p[i]).collect()))
    } else {
        let common = (0..min_depth.saturating_sub(1))
            .take_while(|&i| tree.branches.keys().all(|p| p[i] == first[i]))
            .count();
        remap_paths(tree, |p| Ok(p[common..].to_vec()))
    }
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
    let mut b = Builder::default();
    for (i, t) in trees.iter().enumerate() {
        validate_topology(t)?;
        let prefix = u32::try_from(i).map_err(|_| "入力数が多すぎます。")?;
        for (p, v) in &t.branches {
            let mut path = vec![prefix];
            path.extend_from_slice(p);
            b.append(&path, v)?;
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
    // only topology: its payload values are not copied.
    let mut source = data.branches.values().flatten();
    let mut result = Tree::default();
    for (path, guide_values) in &guide.branches {
        let mut values = Vec::with_capacity(guide_values.len());
        values.extend(source.by_ref().take(guide_values.len()).cloned());
        result.branches.insert(path.clone(), values);
    }
    Ok(result)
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
    let mut result = Tree::default();
    for col in 0..width {
        let mut path = Vec::with_capacity(first_path.len());
        path.extend_from_slice(&first_path[..first_path.len() - 1]);
        path.push(col as u32);
        let values = tree.branches.values().map(|row| row[col].clone()).collect();
        result.branches.insert(path, values);
    }
    Ok(result)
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
            Ok(reparameterize_curves(tree))
        }
    }
}

/// Reparameterize: each curve with exact geometry gets the parameter range [0, 1].
/// Curves without exact geometry (legacy polylines) and other values are kept.
fn reparameterize_curves(tree: &Tree) -> Tree {
    let mut out = tree.clone();
    for values in out.branches.values_mut() {
        for value in values.iter_mut() {
            let replaced = match value {
                Value::Curve(curve) => curve.geometry.as_ref().map(|geometry| {
                    let mut next = (**curve).clone();
                    next.geometry = Some(geometry.unit_domain());
                    Value::Curve(std::sync::Arc::new(next))
                }),
                _ => None,
            };
            if let Some(next) = replaced {
                *value = next;
            }
        }
    }
    out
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

pub(crate) struct BranchMatches<'a> {
    paths: Option<btree_map::Keys<'a, Path, Vec<Value>>>,
    lanes: Vec<BranchLane<'a>>,
}

struct BranchLane<'a> {
    branches: btree_map::Values<'a, Path, Vec<Value>>,
    last: &'a [Value],
}

impl<'a> Iterator for BranchMatches<'a> {
    type Item = BranchMatch<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let path = self.paths.as_mut()?.next()?.clone();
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
        let count = self.paths.as_ref().map_or(0, ExactSizeIterator::len);
        (count, Some(count))
    }
}

/// Lazily match borrowed input trees without cloning their branch maps or values.
pub(crate) fn branch_matches<'a>(inputs: &[&'a Tree]) -> Result<BranchMatches<'a>, String> {
    if inputs.len() > 64 {
        return Err("入力数の上限を超えました。".into());
    }
    let mut master = None;
    let mut best = (0, 0);
    for &tree in inputs {
        validate_topology(tree)?;
        let score = (
            tree.branches.len(),
            tree.branches.keys().map(Vec::len).max().unwrap_or(0),
        );
        if score > best {
            best = score;
            master = Some(tree);
        }
    }
    Ok(BranchMatches {
        paths: master.map(|tree| tree.branches.keys()),
        lanes: inputs
            .iter()
            .map(|tree| BranchLane {
                branches: tree.branches.values(),
                last: &[],
            })
            .collect(),
    })
}

/// Cardinality is checked before any combination is emitted. No Cartesian matrix
/// is materialised. For Cross, the last port varies fastest (NODES policy).
pub struct ItemMatches<'a> {
    lists: Vec<&'a [Value]>,
    mode: MatchMode,
    next: usize,
    count: usize,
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
                MatchMode::Cross => lists.iter().try_fold(1usize, |n, l| {
                    n.checked_mul(l.len())
                        .ok_or("クロス参照の件数が大きすぎます。")
                })?,
            }
        };
        if count > remaining.min(MAX_ITEMS) {
            return Err("データ照合の件数が上限を超えました。".into());
        }
        Ok(Self {
            lists: lists.to_vec(),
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
        if self.mode == MatchMode::Cross {
            let mut n = index;
            for list in self.lists.iter().rev() {
                args.push(&list[n % list.len()]);
                n /= list.len();
            }
            args.reverse();
        } else {
            args.extend(self.lists.iter().map(|l| &l[index.min(l.len() - 1)]));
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
}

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
    for m in branch_matches(&inputs)? {
        check_reference_cancel(cancel)?;
        let mut matches = ItemMatches::new(&m.lists, mode, remaining)?;
        remaining -= matches.cardinality();
        // Reject this branch before expanding repeated geometry or tuples.
        // Every stream has the same paths and cardinality, but different weights.
        for (builder, list) in builders.iter().zip(&m.lists) {
            let weight = (m.path.len() + 1).saturating_add(reference_weight(
                list,
                mode,
                matches.cardinality(),
            ));
            if builder.weight.saturating_add(weight) > MAX_TOTAL_WEIGHT / 2 {
                return Err("データツリーが容量の上限を超えました。".into());
            }
            total_weight = total_weight.saturating_add(weight);
            if total_weight > MAX_TOTAL_WEIGHT {
                return Err(match mode {
                    MatchMode::Cross => "クロス参照が大きすぎます。".into(),
                    _ => "データ照合が大きすぎます。".into(),
                });
            }
        }
        for b in &mut builders {
            b.append(&m.path, &[])?;
        }
        let mut args = Vec::with_capacity(m.lists.len());
        while matches.next_into(&mut args) {
            check_reference_cancel(cancel)?;
            for (b, v) in builders.iter_mut().zip(args.iter().copied()) {
                b.append(&m.path, std::slice::from_ref(v))?;
            }
        }
    }
    check_reference_cancel(cancel)?;
    Ok(builders.into_iter().map(Builder::finish).collect())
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

/// Path mapper subset: literals, uppercase variables, and destination offsets.
/// Separate rules with `|`. For each original path, the first matching rule
/// wins and is applied just once. Unmatched paths stay unchanged; destination
/// collisions append in source order, including explicitly empty branches.
/// No executable expressions, I/O, globbing or external dependencies.
pub fn path_mapper(tree: &Tree, rule: &str) -> Result<Tree, String> {
    const MAX_RULES: usize = 32;
    if rule.len() > 1024 {
        return Err("パスマップが長すぎます。".into());
    }

    #[derive(Clone, Copy)]
    enum Token {
        Literal(u32),
        Variable(usize),
    }
    fn parse(s: &str) -> Result<Vec<Token>, String> {
        let s = s
            .trim()
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .ok_or("パスは {A;B} 形式です。")?;
        let mut tokens = Vec::new();
        for x in s.split(';') {
            let x = x.trim();
            let raw = x.as_bytes();
            let token = if raw.len() == 1 && raw[0].is_ascii_uppercase() {
                Token::Variable(usize::from(raw[0] - b'A'))
            } else if !raw.is_empty() && raw.iter().all(u8::is_ascii_digit) {
                let v = x.parse::<u32>().map_err(|_| "パス番号が範囲外です。")?;
                validate_path(&[v])?;
                Token::Literal(v)
            } else {
                return Err("変数 A〜Z と整数だけを使えます。".into());
            };
            tokens.push(token);
            if tokens.len() > MAX_DEPTH {
                return Err("パスが深すぎます。".into());
            }
        }
        Ok(tokens)
    }
    // Destination expressions are deliberately limited to a single variable
    // plus or minus a nonnegative integer. No arbitrary code or float math.
    #[derive(Clone, Copy)]
    enum Destination {
        Literal(u32),
        Variable(usize, i64),
    }
    fn parse_destination(s: &str) -> Result<Vec<Destination>, String> {
        let inner = s.trim().strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .ok_or("パスは {A;B} 形式です。")?;
        let mut result = Vec::new();
        for part in inner.split(';') {
            let part = part.trim();
            let bytes = part.as_bytes();
            let value = if bytes.first().is_some_and(u8::is_ascii_uppercase) {
                let var = usize::from(bytes[0] - b'A');
                let tail = part[1..].trim();
                let offset = if tail.is_empty() {
                    0
                } else {
                    let sign = match tail.as_bytes()[0] {
                        b'+' => 1_i64,
                        b'-' => -1_i64,
                        _ => return Err("パスの計算は A+1 または A-1 形式です。".into()),
                    };
                    let digits = tail[1..].trim();
                    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("パスの計算には非負整数を指定してください。".into());
                    }
                    let n = digits.parse::<u32>().map_err(|_| "パス番号が範囲外です。")?;
                    validate_path(&[n])?;
                    sign * i64::from(n)
                };
                Destination::Variable(var, offset)
            } else {
                let tokens = parse(&format!("{{{part}}}"))?;
                match tokens.as_slice() {
                    [Token::Literal(v)] => Destination::Literal(*v),
                    _ => return Err("出力パスが無効です。".into()),
                }
            };
            result.push(value);
            if result.len() > MAX_DEPTH {
                return Err("パスが深すぎます。".into());
            }
        }
        Ok(result)
    }
    struct Rule {
        src: Vec<Token>,
        dst: Vec<Destination>,
    }
    impl Rule {
        fn parse(text: &str) -> Result<Self, String> {
            let (left, right) = text
                .split_once("->")
                .ok_or("パスマップは {A;B}->{B;A} 形式です。複数の場合は | で区切ります。")?;
            let src = parse(left)?;
            let dst = parse_destination(right)?;
            let mut declared = [false; 26];
            for token in &src {
                if let Token::Variable(v) = *token {
                    declared[v] = true;
                }
            }
            if dst.iter().any(|t| matches!(*t, Destination::Variable(v, _) if !declared[v])) {
                return Err("出力パスに未定義の変数があります。".into());
            }
            Ok(Self { src, dst })
        }

        fn match_path(&self, path: &[u32]) -> Result<Option<Path>, String> {
            if path.len() != self.src.len() {
                return Ok(None);
            }
            let mut vars = [None; 26];
            for (&index, token) in path.iter().zip(&self.src) {
                match *token {
                    Token::Literal(v) if v != index => return Ok(None),
                    Token::Variable(v)
                        if vars[v].replace(index).is_some_and(|prev| prev != index) =>
                    {
                        return Ok(None);
                    }
                    _ => {}
                }
            }
            let mut result = Vec::with_capacity(self.dst.len());
            for token in &self.dst {
                let index = match *token {
                    Destination::Literal(v) => v,
                    Destination::Variable(v, offset) => {
                        let base = vars[v].ok_or("出力パスに未定義の変数があります。")?;
                        let index = i64::from(base) + offset;
                        u32::try_from(index).map_err(|_| "パス番号が範囲外です。")?
                    }
                };
                validate_path(&[index])?;
                result.push(index);
            }
            Ok(Some(result))
        }
    }

    // Parse all rules before mapping, so a typo in an unused rule is not
    // silently accepted just because an earlier rule matched the data.
    let mut rules = Vec::new();
    for (i, part) in rule.split('|').enumerate() {
        if i >= MAX_RULES {
            return Err("パスマップの規則は 32 個までです。".into());
        }
        rules.push(Rule::parse(part)?);
    }
    remap_paths(tree, |path| {
        for rule in &rules {
            if let Some(mapped) = rule.match_path(path)? {
                return Ok(mapped);
            }
        }
        Ok(path.to_vec())
    })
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
    for (p, v) in &tree.branches {
        if v.is_empty() {
            b.append(p, &[])?;
            continue;
        }
        // At most MAX_ITEMS chunks and MAX_ITEMS existing branch keys
        // can advance this counter, well within the valid path-index range.
        let mut index = 0u32;
        let mut path = p.clone();
        path.push(0);
        let last = p.len();
        for chunk in v.chunks(size) {
            while tree.branches.get(&path).is_some_and(Vec::is_empty) {
                index += 1;
                path[last] = index;
            }
            b.append(&path, chunk)?;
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
    let weight = list
        .iter()
        .fold(0usize, |sum, value| sum.saturating_add(value.weight()));
    if weight > MAX_TOTAL_WEIGHT / 2 {
        return Err("リストの容量が上限を超えました。".into());
    }
    let (mut yes, mut no) = (Vec::new(), Vec::new());
    for (i, v) in list.iter().enumerate() {
        if pattern[i % pattern.len()] {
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
