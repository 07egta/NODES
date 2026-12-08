//! Node-local missing Sets/Tree output contracts. Not native graph ports.
//! Reuse the existing set, membership and topology kernels.
use crate::data_tree::{self, Path};
use crate::engine::cancelled;
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};

/// Ordered GH1 Create Set outputs S/M for each original branch. The current
/// set kernel accepts finite numbers/points; membership keeps its work bound.
/// Neither output is published on error or cancellation.
pub fn create_set_outputs(tree: &Tree, stop: &dyn Fn() -> bool) -> Result<[Tree; 2], String> {
    cancelled(stop)?;
    data_tree::validate_topology(tree)?;
    let mut set = Tree::default();
    let mut map = Tree::default();
    for (path, items) in &tree.branches {
        cancelled(stop)?;
        let distinct = crate::math_nodes::run_list(NodeKind::CreateSet, &[items], stop)?;
        let indices = crate::data_tree_nodes::run_list(
            NodeKind::MemberIndex,
            &[&distinct, items],
            MAX_ITEMS,
            MAX_TOTAL_WEIGHT / 2,
            stop,
        )?;
        if indices.len() != items.len() {
            return Err("集合と元のリストの対応が一致しません。".into());
        }
        set.branches.insert(path.clone(), distinct);
        map.branches.insert(path.clone(), indices);
    }
    data_tree::validate_topology(&set)?;
    data_tree::validate_topology(&map)?;
    if set.weight().saturating_add(map.weight()) > MAX_TOTAL_WEIGHT / 2 {
        return Err("集合の出力容量が上限を超えました。".into());
    }
    cancelled(stop)?;
    Ok([set, map])
}

/// Paths are topology metadata, not a fabricated runtime Value::Path.
#[derive(Debug, PartialEq, Eq)]
pub struct TreeStatisticsOutputs {
    /// GH1 C: number of branches, including explicit empty branches.
    pub branch_count: usize,
    /// Total item slots across all branches; NODES-only summary metadata.
    pub item_count: usize,
    /// Original paths in lexicographic BTreeMap order.
    pub paths: Vec<Path>,
    /// Item count for each corresponding path.
    pub lengths: Vec<usize>,
}

pub fn tree_statistics_outputs(
    tree: &Tree,
    stop: &dyn Fn() -> bool,
) -> Result<TreeStatisticsOutputs, String> {
    cancelled(stop)?;
    data_tree::validate_topology(tree)?;

    // Avoid an intermediate Vec<(Path, usize)>: reserve the two result arrays
    // once and clone each source path exactly once. Cancellation is checked
    // during the scan so large trees do not become one uninterruptible copy.
    let branch_count = tree.branches.len();
    let mut paths = Vec::with_capacity(branch_count);
    let mut lengths = Vec::with_capacity(branch_count);
    let mut item_count = 0usize;
    for (path, items) in &tree.branches {
        cancelled(stop)?;
        item_count = item_count
            .checked_add(items.len())
            .ok_or_else(|| "データツリーの要素数が上限を超えました。".to_owned())?;
        paths.push(path.clone());
        lengths.push(items.len());
    }
    cancelled(stop)?;
    Ok(TreeStatisticsOutputs {
        branch_count,
        item_count,
        paths,
        lengths,
    })
}

/// Borrow each branch once. The original path, not the ordinal, identifies
/// the source branch. Dynamic graph port allocation/rewiring is a separate task.
#[derive(Debug, PartialEq)]
pub struct ExplodedBranch<'a> {
    pub ordinal: usize,
    pub path: &'a [u32],
    pub items: &'a [Value],
}

pub fn explode_tree_outputs<'a>(
    tree: &'a Tree,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<ExplodedBranch<'a>>, String> {
    cancelled(stop)?;
    data_tree::validate_topology(tree)?;
    let mut outputs = Vec::with_capacity(tree.branches.len());
    for (ordinal, (path, items)) in tree.branches.iter().enumerate() {
        cancelled(stop)?;
        outputs.push(ExplodedBranch {
            ordinal,
            path,
            items,
        });
    }
    cancelled(stop)?;
    Ok(outputs)
}
