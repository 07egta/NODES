//! Node-local Grasshopper Sort List contract (K, A, B, ...).
//!
//! Reuse the existing numeric keyed permutation; this is not a new sorting
//! engine or a change to the legacy node IDs/ports. Graph registration belongs
//! to the native multi-port migration (#1042, #1043, #1046).
use crate::data_tree as dt;
use crate::engine::cancelled;
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeKind, Tree, Value};

/// The existing branch matcher accepts at most 64 connected inputs, including K.
/// Bound even disconnected slots so output allocation is bounded.
const MAX_VALUE_LISTS: usize = 63;

/// Compute K and the synchronous value outputs, in physical port order.
///
/// Each supplied slot is a connected tree (Some) or an unconnected input
/// (None). Zero slots means the default optional A is unconnected.
/// Unconnected outputs have no branches. Connected empty branches are not
/// treated as unconnected. Every connected list must match the key length
/// within each matched branch; errors/cancellation publish no partial result.
///
/// Keys must be finite numbers. Equal keys retain the existing NODES stable
/// order; Grasshopper's public contract does not guarantee a tie order.
pub fn solve(
    keys: &Tree,
    values: &[Option<&Tree>],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Tree>, String> {
    cancelled(stop)?;
    if values.len() > MAX_VALUE_LISTS {
        return Err("値リストの入力数が上限を超えました。".into());
    }
    let mut inputs = vec![keys];
    let mut lanes = vec![0];
    for (index, value) in values.iter().enumerate() {
        if let Some(tree) = value {
            inputs.push(*tree);
            lanes.push(index + 1);
        }
    }

    let output_count = values.len().max(1) + 1;
    let mut outputs = vec![Tree::default(); output_count];
    let mut counts = vec![0usize; output_count];
    let mut weights = vec![0usize; output_count];
    let mut total_weight = 0usize;

    // Same ordinal branch matching and topology selection as other list nodes.
    // No flattening, per-item broadcasting, truncation, or Cartesian matching.
    for entry in dt::branch_matches(&inputs)? {
        cancelled(stop)?;
        let key_list = entry.lists[0];
        let len = key_list.len();
        if entry.lists.iter().any(|list| list.len() != len) {
            return Err("キーの数と値の数が同じではありません。".into());
        }

        // Preflight all output lanes before cloning any values in this branch.
        for (&lane, list) in lanes.iter().zip(&entry.lists) {
            cancelled(stop)?;
            counts[lane] = counts[lane].saturating_add(len);
            let weight = list.iter().fold(entry.path.len() + 1, |sum, value| {
                sum.saturating_add(value.weight())
            });
            weights[lane] = weights[lane].saturating_add(weight);
            total_weight = total_weight.saturating_add(weight);
            if counts[lane] > MAX_ITEMS
                || weights[lane] > MAX_TOTAL_WEIGHT / 2
                || total_weight > MAX_TOTAL_WEIGHT
            {
                return Err("並べ替えの出力が容量の上限を超えました。".into());
            }
        }

        // Sort ordinal values ONCE using the existing stable numeric keyed sort.
        // Every output uses exactly that permutation, including K itself.
        let ordinals: Vec<_> = (0..len).map(|i| Value::Number(i as f64)).collect();
        let order =
            crate::gh_gaps2::run_list(NodeKind::SetSortByKeys, &[&ordinals, key_list], stop)?;
        cancelled(stop)?;
        let order = order
            .iter()
            .map(|value| value.number().map(|index| index as usize))
            .collect::<Result<Vec<_>, _>>()?;
        for (&lane, list) in lanes.iter().zip(&entry.lists) {
            let mut sorted = Vec::with_capacity(len);
            for &index in &order {
                cancelled(stop)?;
                sorted.push(
                    list.get(index)
                        .ok_or("並べ替えの順序が無効です。")?
                        .clone(),
                );
            }
            outputs[lane].branches.insert(entry.path.clone(), sorted);
        }
    }

    for tree in &outputs {
        cancelled(stop)?;
        dt::validate_topology(tree)?;
    }
    Ok(outputs)
}
