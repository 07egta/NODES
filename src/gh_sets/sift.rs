//! Node-local Sift Pattern contract. Runtime Tree still cannot carry Null.
use crate::data_tree::{self as dt, Slot};
use crate::engine::cancelled;
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Tree, Value};
use std::collections::BTreeMap;

/// GH1's initial two outputs. The configured count is independent of pattern data.
pub const DEFAULT_OUTPUT_COUNT: usize = 2;
/// NODES safety limit, not a Grasshopper limit; matches the old selector range.
pub const MAX_OUTPUT_COUNT: usize = 1001;

pub type SiftList = Vec<Slot<Value>>;
pub type SiftTree = BTreeMap<dt::Path, SiftList>;

fn check_output_count(count: usize) -> Result<(), String> {
    if !(1..=MAX_OUTPUT_COUNT).contains(&count) {
        return Err("Sift の出力数が範囲外です。".into());
    }
    Ok(())
}

fn check_weight(weight: usize) -> Result<(), String> {
    if weight > MAX_TOTAL_WEIGHT / 2 {
        return Err("Sift の出力が容量の上限を超えました。".into());
    }
    Ok(())
}

// Count every placeholder and each retained payload before allocating outputs.
fn branch_weight(
    items: &[Slot<Value>],
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<usize, String> {
    if items.len() > MAX_ITEMS {
        return Err("Sift のリストが長すぎます。".into());
    }
    let mut weight = items.len().saturating_mul(count);
    for (index, item) in items.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        match item {
            Slot::Item(value) => {
                weight = weight.saturating_add(value.weight().saturating_sub(1));
            }
            Slot::Null => {}
            Slot::Missing => return Err("Sift の入力項目が欠落しています。".into()),
        }
    }
    check_weight(weight)?;
    Ok(weight)
}

fn route_branch(
    items: &[Slot<Value>],
    pattern: &[Value],
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<SiftList>, String> {
    cancelled(stop)?;
    if items.is_empty() {
        return Ok(vec![Vec::new(); count]);
    }
    if pattern.is_empty() || pattern.len() > MAX_ITEMS {
        return Err("Sift のパターンが空、または長すぎます。".into());
    }
    // The public descriptions do not settle invalid-index behavior. Reject
    // invalid indices atomically rather than wrapping or dropping data.
    let mut indices = Vec::with_capacity(pattern.len());
    for (index, value) in pattern.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        let number = value.number()?;
        if number.fract() != 0. || number < 0. || number >= count as f64 {
            return Err(format!("Sift のパターン {} 番目が範囲外です。", index + 1));
        }
        indices.push(number as usize);
    }
    let mut outputs = Vec::with_capacity(count);
    for _ in 0..count {
        cancelled(stop)?;
        outputs.push(vec![Slot::Null; items.len()]);
    }
    for (index, item) in items.iter().enumerate() {
        if index.is_multiple_of(1024) {
            cancelled(stop)?;
        }
        outputs[indices[index % indices.len()]][index] = item.clone();
    }
    cancelled(stop)?;
    Ok(outputs)
}

/// Sift one list into exactly `count` outputs, in integer-index order.
/// A present Null remains a Null; Missing is not an input list item.
/// The caller supplies the count from its authored output schema.
pub fn sift_pattern_branch(
    items: &[Slot<Value>],
    pattern: &[Value],
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<SiftList>, String> {
    cancelled(stop)?;
    check_output_count(count)?;
    branch_weight(items, count, stop)?;
    route_branch(items, pattern, count, stop)
}

/// Adapt existing native trees using the existing branch matching policy.
/// This returns independent slot trees, NOT routable native Tree/Value outputs.
/// Every matched path (including an empty branch) exists in each output.
pub fn sift_pattern_trees(
    list: &Tree,
    pattern: &Tree,
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<SiftTree>, String> {
    cancelled(stop)?;
    check_output_count(count)?;
    let mut outputs = vec![BTreeMap::new(); count];
    let mut weight = 0usize;
    let mut total_items = 0usize;
    for matched in dt::branch_matches(&[list, pattern])? {
        cancelled(stop)?;
        let items: SiftList = matched.lists[0].iter().cloned().map(Slot::Item).collect();
        total_items = total_items.saturating_add(items.len());
        if total_items > MAX_ITEMS {
            return Err("Sift の出力リストが長すぎます。".into());
        }
        let path_weight = (matched.path.len() + 1).saturating_mul(count);
        weight = weight
            .saturating_add(branch_weight(&items, count, stop)?)
            .saturating_add(path_weight);
        check_weight(weight)?;
        let branches = route_branch(&items, matched.lists[1], count, stop)?;
        for (output, branch) in outputs.iter_mut().zip(branches) {
            output.insert(matched.path.clone(), branch);
        }
    }
    cancelled(stop)?;
    Ok(outputs)
}
