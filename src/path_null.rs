//! Path/Null component contracts independent of the graph's runtime Value enum.
//! Use the existing Path, Slot, topology limits and remap builder. Null-specific
//! APIs borrow caller-owned items, allowing the future native Null variant to
//! use them without a second persistent tree representation.
use crate::data_tree::{self as dt, Path, Slot};
use crate::engine::cancelled;
use crate::gh_tree_mask::PathMask;
use crate::model::{MAX_ITEMS, Tree, Value};
use std::collections::BTreeMap;

pub const MAX_REPLACEMENT_RULES: usize = 32;

/// Construct one path item. An empty input is not a valid path item.
pub fn construct_path(indices: &[Value]) -> Result<Path, String> {
    if indices.is_empty() || indices.len() > dt::MAX_DEPTH {
        return Err("パスは 1〜32 個の番号で構成してください。".into());
    }
    let mut path = Vec::with_capacity(indices.len());
    for value in indices {
        let n = value.number()?;
        if n.fract() != 0.0 || !(0.0..=f64::from(i32::MAX)).contains(&n) {
            return Err("パスの番号は非負整数で範囲内にしてください。".into());
        }
        path.push(n as u32);
    }
    dt::validate_path(&path)?;
    Ok(path)
}

/// Deconstruct one validated path into the integer indices used by Construct Path.
/// The current runtime represents numbers as f64; every allowed index is exact.
pub fn deconstruct_path(path: &[u32]) -> Result<Vec<Value>, String> {
    dt::validate_path(path)?;
    Ok(path
        .iter()
        .map(|&index| Value::Number(f64::from(index)))
        .collect())
}

/// Construct one path item per nonempty branch, preserving source paths.
/// An explicit empty branch remains empty; an absent branch is not created.
/// This typed API is not a graph Value or a new project serialization format.
pub fn construct_paths(
    tree: &Tree,
    cancel: &dyn Fn() -> bool,
) -> Result<BTreeMap<Path, Vec<Path>>, String> {
    cancelled(cancel)?;
    dt::validate_topology(tree)?;
    let mut out = BTreeMap::new();
    for (path, values) in &tree.branches {
        cancelled(cancel)?;
        let items = if values.is_empty() {
            Vec::new()
        } else {
            vec![construct_path(values)?]
        };
        out.insert(path.clone(), items);
    }
    cancelled(cancel)?;
    Ok(out)
}

/// GH1 Path Compare compares a path with a mask, not another path item.
pub fn path_compare(path: &[u32], mask: &str) -> Result<bool, String> {
    PathMask::parse(mask)?.matches(path)
}

/// Replace matching original paths simultaneously with validated destination
/// paths. First matching rule wins; unmatched paths survive. The existing
/// remap builder appends collisions in original lexicographic branch order.
/// These precedence and collision choices are explicit NODES policy pending
/// a GH executable oracle. No item/branch matching settings are modified.
pub fn replace_paths(
    tree: &Tree,
    rules: &[(&str, &[u32])],
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    cancelled(cancel)?;
    if rules.len() > MAX_REPLACEMENT_RULES {
        return Err("パスの置換規則は 32 個までです。".into());
    }
    // Validate every rule before mapping, even rules that cannot match.
    let mut compiled = Vec::with_capacity(rules.len());
    for &(mask, destination) in rules {
        cancelled(cancel)?;
        dt::validate_path(destination)?;
        compiled.push((PathMask::parse(mask)?, destination));
    }
    let out = dt::remap_paths(tree, |path| {
        cancelled(cancel)?;
        for (mask, destination) in &compiled {
            if mask.matches(path)? {
                return Ok(destination.to_vec());
            }
        }
        Ok(path.to_vec())
    })?;
    cancelled(cancel)?;
    Ok(out)
}

/// Look up an existing slot without inventing a null for an absent item.
/// The caller can independently inspect the Option to distinguish an empty
/// branch from a missing branch.
pub fn slot_at<T>(
    branch: Option<&[T]>,
    index: usize,
    is_null: impl FnOnce(&T) -> bool,
) -> Slot<&T> {
    match branch.and_then(|items| items.get(index)) {
        None => Slot::Missing,
        Some(item) => {
            if is_null(item) {
                Slot::Null
            } else {
                Slot::Item(item)
            }
        }
    }
}

fn check_count(count: usize) -> Result<(), String> {
    if count > MAX_ITEMS {
        Err("データの件数が上限を超えました。".into())
    } else {
        Ok(())
    }
}

/// Item-preserving null predicate. The invalidity predicate is deliberately
/// separate; a numeric zero or empty payload is not intrinsically null.
pub fn null_flags<T>(
    items: &[T],
    is_null: impl Fn(&T) -> bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<bool>, String> {
    cancelled(cancel)?;
    check_count(items.len())?;
    let mut flags = Vec::with_capacity(items.len());
    for item in items {
        cancelled(cancel)?;
        flags.push(is_null(item));
    }
    cancelled(cancel)?;
    Ok(flags)
}

pub type BorrowedTree<'a, T> = BTreeMap<Path, Vec<&'a T>>;

/// Clean Tree core: always filter nulls; optionally filter invalid items
/// and optionally remove empty branches (including newly emptied branches).
/// Only references are copied; a caller materializing native Values must
/// still use the ordinary engine topology/weight validation.
pub fn clean_tree<'a, T>(
    branches: &'a BTreeMap<Path, Vec<T>>,
    clean_invalid: bool,
    clean_empty: bool,
    is_null: impl Fn(&T) -> bool,
    is_invalid: impl Fn(&T) -> bool,
    cancel: &dyn Fn() -> bool,
) -> Result<BorrowedTree<'a, T>, String> {
    cancelled(cancel)?;
    check_count(branches.len())?;
    let mut count = 0usize;
    for (path, items) in branches {
        cancelled(cancel)?;
        dt::validate_path(path)?;
        count = count.saturating_add(items.len());
        check_count(count)?;
    }
    let mut out = BTreeMap::new();
    for (path, items) in branches {
        cancelled(cancel)?;
        let mut kept = Vec::new();
        for item in items {
            cancelled(cancel)?;
            if !(is_null(item) || clean_invalid && is_invalid(item)) {
                kept.push(item);
            }
        }
        if !clean_empty || !kept.is_empty() {
            out.insert(path.clone(), kept);
        }
    }
    cancelled(cancel)?;
    Ok(out)
}

/// Replace items requiring replacement in one already matched branch.
/// The caller chooses the null/invalid predicate. Keep the original length
/// and use the replacement at the same index, repeating the final replacement
/// when necessary. Missing replacement or a replacement that itself requires
/// replacement is an error only when it is actually needed.
/// Return borrowed items and the replacement count; no payload amplification
/// occurs here. The caller must apply ordinary output weight checks.
pub fn replace_nulls_in_branch<'a, T>(
    items: &'a [T],
    replacements: &'a [T],
    needs_replacement: impl Fn(&T) -> bool,
    cancel: &dyn Fn() -> bool,
) -> Result<(Vec<&'a T>, usize), String> {
    cancelled(cancel)?;
    check_count(items.len())?;
    check_count(replacements.len())?;
    let mut out = Vec::with_capacity(items.len());
    let mut replaced = 0;
    for (index, item) in items.iter().enumerate() {
        cancelled(cancel)?;
        if !needs_replacement(item) {
            out.push(item);
            continue;
        }
        let replacement = replacements
            .get(index)
            .or_else(|| replacements.last())
            .ok_or("置き換えるデータがありません。")?;
        if needs_replacement(replacement) {
            return Err("置き換えるデータも Null または無効です。".into());
        }
        out.push(replacement);
        replaced += 1;
    }
    cancelled(cancel)?;
    Ok((out, replaced))
}
