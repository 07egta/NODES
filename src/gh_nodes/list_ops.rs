//! Internal kernels for Sets list components. Graph adapters retain their own
//! item, weight and parameter limits; these slice kernels are independently testable.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use crate::engine::cancelled;
use crate::model::Value;
use std::cmp::Ordering;

fn tick(i: usize, cancel: &dyn Fn() -> bool) -> Result<(), String> {
    if i & 1023 == 0 {
        cancelled(cancel)?;
    }
    Ok(())
}

pub(crate) fn integer(n: f64) -> Result<i64, String> {
    // Every integer in this range is exactly representable as f64.
    const EXACT: f64 = 9_007_199_254_740_992.;
    if n.fract() != 0. || !(-EXACT..=EXACT).contains(&n) {
        return Err("番号は範囲内の整数にしてください。".into());
    }
    Ok(n as i64)
}

fn normalize(raw: i64, len: usize, wrap: bool) -> Result<usize, String> {
    let span = i64::try_from(len).map_err(|_| "リストが長すぎます。")?;
    if span == 0 {
        return Err("空のリストに番号はありません。".into());
    }
    if wrap {
        Ok(raw.rem_euclid(span) as usize)
    } else if (0..span).contains(&raw) {
        Ok(raw as usize)
    } else {
        Err(format!("番号 {raw} は範囲外です。"))
    }
}

fn append_items<'a>(
    out: &mut Vec<Value>,
    items: impl Iterator<Item = &'a Value>,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    for (i, item) in items.enumerate() {
        tick(i, cancel)?;
        out.push(item.clone());
    }
    Ok(())
}

pub(crate) fn copy_items<'a>(
    items: impl Iterator<Item = &'a Value>,
    count: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let mut out = Vec::with_capacity(count);
    append_items(&mut out, items, cancel)?;
    Ok(out)
}

pub(crate) fn select_items(
    list: &[Value],
    indices: &[Value],
    wrap: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if list.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(indices.len());
    for (i, index) in indices.iter().enumerate() {
        tick(i, cancel)?;
        let at = normalize(integer(index.number()?)?, list.len(), wrap)?;
        out.push(list[at].clone());
    }
    Ok(out)
}

pub(crate) fn cull_pattern(
    list: &[Value],
    pattern: &[Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if list.is_empty() || pattern.is_empty() {
        return Ok(Vec::new());
    }
    let mut mask = Vec::with_capacity(pattern.len());
    let mut kept = 0;
    for (i, value) in pattern.iter().enumerate() {
        tick(i, cancel)?;
        let keep = value.number()? != 0.;
        kept += keep as usize;
        mask.push(keep);
    }
    if kept == 0 {
        return Ok(Vec::new());
    }
    if kept == mask.len() {
        return copy_items(list.iter(), list.len(), cancel);
    }
    let count = list.len() / mask.len() * kept
        + mask[..list.len() % mask.len()]
            .iter()
            .filter(|&&b| b)
            .count();
    let mut out = Vec::with_capacity(count);
    for (i, (item, &keep)) in list.iter().zip(mask.iter().cycle()).enumerate() {
        tick(i, cancel)?;
        if keep {
            out.push(item.clone());
        }
    }
    Ok(out)
}

pub(crate) fn cull_indices(
    list: &[Value],
    indices: &[Value],
    wrap: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if list.is_empty() {
        return Ok(Vec::new());
    }
    if indices.is_empty() {
        return copy_items(list.iter(), list.len(), cancel);
    }
    // Dense byte mask: O(n + m), with no allocation per distinct index.
    let mut removed = vec![false; list.len()];
    let mut count = list.len();
    for (i, index) in indices.iter().enumerate() {
        tick(i, cancel)?;
        let at = normalize(integer(index.number()?)?, list.len(), wrap)?;
        if !removed[at] {
            removed[at] = true;
            count -= 1;
        }
    }
    let mut out = Vec::with_capacity(count);
    for (i, (value, remove)) in list.iter().zip(removed).enumerate() {
        tick(i, cancel)?;
        if !remove {
            out.push(value.clone());
        }
    }
    Ok(out)
}

pub(crate) fn replace_items(
    list: &[Value],
    indices: &[Value],
    values: &[Value],
    wrap: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if list.is_empty() {
        return Ok(Vec::new());
    }
    if indices.is_empty() {
        return copy_items(list.iter(), list.len(), cancel);
    }
    if values.is_empty() {
        return Err("置換データがありません。".into());
    }
    // Record only the final edit per position. This avoids cloning payloads
    // that will immediately be overwritten, and clones the result just once.
    let mut edits = vec![usize::MAX; list.len()];
    for (i, index) in indices.iter().enumerate() {
        tick(i, cancel)?;
        let at = normalize(integer(index.number()?)?, list.len(), wrap)?;
        edits[at] = i.min(values.len() - 1);
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, (value, edit)) in list.iter().zip(edits).enumerate() {
        tick(i, cancel)?;
        out.push(values.get(edit).unwrap_or(value).clone());
    }
    Ok(out)
}

pub(crate) fn insert_items(
    list: &[Value],
    indices: &[Value],
    values: &[Value],
    wrap: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if indices.is_empty() {
        return copy_items(list.iter(), list.len(), cancel);
    }
    if values.is_empty() {
        return Err("挿入データがありません。".into());
    }
    let count = list
        .len()
        .checked_add(indices.len())
        .ok_or("挿入件数が多すぎます。")?;
    let gaps = list.len().checked_add(1).ok_or("挿入位置が多すぎます。")?;
    // An insertion index is a gap in the original list, including its end.
    // Keep the original ordinal in the key, so an unstable sort still preserves
    // input order for duplicate positions. Already ordered edits skip sorting.
    let mut edits = Vec::with_capacity(indices.len());
    for (i, index) in indices.iter().enumerate() {
        tick(i, cancel)?;
        let at = normalize(integer(index.number()?)?, gaps, wrap)?;
        edits.push((at, i));
    }
    if !edits.is_sorted() {
        edits.sort_unstable();
    }
    cancelled(cancel)?;
    let mut out = Vec::with_capacity(count);
    let mut start = 0;
    for (i, (at, ordinal)) in edits.into_iter().enumerate() {
        tick(i, cancel)?;
        append_items(&mut out, list[start..at].iter(), cancel)?;
        out.push(values[ordinal.min(values.len() - 1)].clone());
        start = at;
    }
    append_items(&mut out, list[start..].iter(), cancel)?;
    Ok(out)
}

pub(crate) fn shift(
    list: &[Value],
    offset: i64,
    wrap: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if list.is_empty() {
        return Ok(Vec::new());
    }
    if wrap {
        let start = normalize(offset, list.len(), true)?;
        copy_items(
            list[start..].iter().chain(&list[..start]),
            list.len(),
            cancel,
        )
    } else {
        let cut = usize::try_from(offset.unsigned_abs())
            .unwrap_or(usize::MAX)
            .min(list.len());
        let slice = if offset >= 0 {
            &list[cut..]
        } else {
            &list[..list.len() - cut]
        };
        copy_items(slice.iter(), slice.len(), cancel)
    }
}

pub(crate) fn sub_list(
    list: &[Value],
    start: i64,
    count: usize,
    wrap: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if list.is_empty() || count == 0 {
        return Ok(Vec::new());
    }
    if wrap {
        let start = normalize(start, list.len(), true)?;
        copy_items(
            list[start..]
                .iter()
                .chain(&list[..start])
                .cycle()
                .take(count),
            count,
            cancel,
        )
    } else {
        // Intersect the half-open window [start, start + count) with the list,
        // so a negative start consumes part of the requested count.
        let len = list.len() as i128;
        let lo = i128::from(start).clamp(0, len);
        let hi = (i128::from(start) + count as i128).clamp(lo, len);
        let (lo, hi) = (lo as usize, hi as usize);
        copy_items(list[lo..hi].iter(), hi - lo, cancel)
    }
}

// Finite numeric comparison: -0 and +0 are equal keys.
fn compare(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

pub(crate) fn sort_numbers(
    list: &[Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    let mut values = Vec::with_capacity(list.len());
    for (i, value) in list.iter().enumerate() {
        tick(i, cancel)?;
        values.push(value.number()?);
    }
    values.sort_by(|a, b| compare(*a, *b));
    cancelled(cancel)?;
    let mut out = Vec::with_capacity(values.len());
    for (i, value) in values.into_iter().enumerate() {
        tick(i, cancel)?;
        out.push(Value::Number(value));
    }
    Ok(out)
}

pub(crate) fn sort_by_keys(
    list: &[Value],
    keys: &[Value],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(cancel)?;
    if keys.len() != list.len() {
        return Err("キーの数と値の数が同じではありません。".into());
    }
    // Sort compact keys with their original ordinal, not geometry payloads.
    // A total tie-break by ordinal guarantees stability without sort scratch.
    let mut order = Vec::with_capacity(keys.len());
    let mut sorted = true;
    let mut previous = f64::NEG_INFINITY;
    for (i, key) in keys.iter().enumerate() {
        tick(i, cancel)?;
        let key = key.number()?;
        sorted &= previous <= key;
        previous = key;
        order.push((key, i));
    }
    if sorted {
        return copy_items(list.iter(), list.len(), cancel);
    }
    order.sort_unstable_by(|a, b| compare(a.0, b.0).then(a.1.cmp(&b.1)));
    cancelled(cancel)?;
    copy_items(order.into_iter().map(|(_, i)| &list[i]), list.len(), cancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::Instant;

    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().copied().map(Value::Number).collect()
    }

    #[test]
    fn boundaries_and_duplicate_edits() {
        let data = nums(&[10., 20., 30., 40.]);
        let stop = || false;
        let indices = nums(&[-1., 4., -5., 0.]);
        assert_eq!(
            select_items(&data, &indices, true, &stop).unwrap(),
            nums(&[40., 10., 40., 10.])
        );
        assert!(select_items(&data, &indices, false, &stop).is_err());
        assert!(select_items(&data, &nums(&[1.5]), true, &stop).is_err());
        assert!(select_items(&data, &nums(&[f64::NAN]), true, &stop).is_err());
        assert_eq!(
            cull_indices(&data, &indices, true, &stop).unwrap(),
            nums(&[20., 30.])
        );
        assert_eq!(
            cull_pattern(&data, &nums(&[0., -0.25, 1.]), &stop).unwrap(),
            nums(&[20., 30.])
        );
        assert_eq!(
            replace_items(&data, &indices, &nums(&[1., 2., 3.]), true, &stop).unwrap(),
            nums(&[3., 20., 30., 3.])
        );
        assert_eq!(
            insert_items(
                &data,
                &nums(&[2., 0., 2., 4.]),
                &nums(&[1., 2., 3., 4.]),
                false,
                &stop,
            )
            .unwrap(),
            nums(&[2., 10., 20., 1., 3., 30., 40., 4.])
        );
        assert_eq!(
            insert_items(&data, &nums(&[-1., 5.]), &nums(&[9., 8.]), true, &stop).unwrap(),
            nums(&[8., 10., 20., 30., 40., 9.])
        );
        assert!(insert_items(&data, &nums(&[-1.]), &nums(&[9.]), false, &stop).is_err());
        assert_eq!(
            insert_items(&[], &nums(&[-7., 3.]), &nums(&[1., 2.]), true, &stop).unwrap(),
            nums(&[1., 2.])
        );
        assert!(insert_items(&data, &nums(&[1.]), &[], false, &stop).is_err());
        assert!(replace_items(&data, &nums(&[1.]), &[], false, &stop).is_err());
        assert_eq!(replace_items(&data, &[], &[], false, &stop).unwrap(), data);
        assert_eq!(insert_items(&data, &[], &[], false, &stop).unwrap(), data);
        assert_eq!(
            shift(&data, -1, true, &stop).unwrap(),
            nums(&[40., 10., 20., 30.])
        );
        assert_eq!(
            shift(&data, -1, false, &stop).unwrap(),
            nums(&[10., 20., 30.])
        );
        assert!(shift(&data, i64::MIN, false, &stop).unwrap().is_empty());
        assert_eq!(
            sub_list(&data, -1, 6, true, &stop).unwrap(),
            nums(&[40., 10., 20., 30., 40., 10.])
        );
        assert_eq!(sub_list(&data, 3, 100, false, &stop).unwrap(), nums(&[40.]));
        assert!(sub_list(&[], -3, 5, true, &stop).unwrap().is_empty());
    }

    #[test]
    fn stable_sort_signed_zero_and_generic_payload() {
        let stop = || false;
        let points = vec![
            Value::Point([1., 0., 0.]),
            Value::Point([2., 0., 0.]),
            Value::Point([3., 0., 0.]),
            Value::Point([4., 0., 0.]),
        ];
        let sorted = sort_by_keys(&points, &nums(&[0., -0., -2., 0.]), &stop).unwrap();
        assert_eq!(
            sorted,
            vec![
                points[2].clone(),
                points[0].clone(),
                points[1].clone(),
                points[3].clone()
            ]
        );
        let sorted = sort_numbers(&nums(&[0., -0., 1., -1., 0.]), &stop).unwrap();
        assert_eq!(sorted, nums(&[-1., 0., -0., 0., 1.]));
        assert!(!sorted[1].number().unwrap().is_sign_negative());
        assert!(sorted[2].number().unwrap().is_sign_negative());
        assert!(sort_by_keys(&points, &nums(&[0.]), &stop).is_err());
        assert!(sort_numbers(&nums(&[f64::INFINITY]), &stop).is_err());
    }

    #[test]
    fn cancel_inside_long_scans() {
        let list = nums(&vec![1.; 8192]);
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        assert!(cull_pattern(&list, &nums(&[1., 0.]), &stop).is_err());
        calls.set(0);
        assert!(copy_items(list.iter(), list.len(), &stop).is_err());
    }

    #[test]
    fn small_cull_and_insert_match_reference() {
        let stop = || false;
        for n in 1..=8i32 {
            let list = (0..n).map(|i| Value::Number(i as f64)).collect::<Vec<_>>();
            for a in -12i32..=12 {
                for b in -12i32..=12 {
                    let indices = nums(&[a as f64, b as f64, a as f64]);
                    let payload = nums(&[101., 102.]);
                    let removed = [a, b].map(|i| i.rem_euclid(n) as usize);
                    let expected: Vec<_> = list
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !removed.contains(i))
                        .map(|(_, v)| v.clone())
                        .collect();
                    assert_eq!(
                        cull_indices(&list, &indices, true, &stop).unwrap(),
                        expected
                    );
                    let mut old = BTreeMap::<usize, Vec<Value>>::new();
                    for (i, raw) in [a, b, a].into_iter().enumerate() {
                        old.entry(raw.rem_euclid(n + 1) as usize)
                            .or_default()
                            .push(payload[i.min(1)].clone());
                    }
                    let mut expected = Vec::new();
                    for i in 0..=list.len() {
                        if let Some(edits) = old.get(&i) {
                            expected.extend(edits.iter().cloned());
                        }
                        if let Some(value) = list.get(i) {
                            expected.push(value.clone());
                        }
                    }
                    assert_eq!(
                        insert_items(&list, &indices, &payload, true, &stop).unwrap(),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn graph_wrap_ports_and_legacy_defaults_survive_reload() {
        use crate::engine::Evaluator;
        use crate::model::{Graph, NodeId, NodeKind, Tree};
        use crate::persistence::{Project, decode_project};

        fn bake(graph: &mut Graph, values: &[f64]) -> NodeId {
            let id = graph.add(NodeKind::Number, [0.; 2]).unwrap();
            let tree = Tree {
                branches: [(vec![2, 3], nums(values)), (vec![8], vec![])].into(),
            };
            graph.bake_node(id, &tree).unwrap();
            id
        }

        let mut graph = Graph::default();
        let source = bake(&mut graph, &[10., 20., 30.]);
        let negative_index = bake(&mut graph, &[-1.]);
        let normal_index = bake(&mut graph, &[1.]);
        let payload = bake(&mut graph, &[99.]);
        let insert = graph.add(NodeKind::InsertItems, [0.; 2]).unwrap();
        let legacy_insert = graph.add(NodeKind::InsertItems, [0.; 2]).unwrap();
        for (node, index) in [(insert, negative_index), (legacy_insert, normal_index)] {
            graph.connect(source, node, "list").unwrap();
            graph.connect(index, node, "index").unwrap();
            graph.connect(payload, node, "value").unwrap();
        }
        graph
            .node_mut(insert)
            .unwrap()
            .params
            .insert("wrap".into(), 1.);
        graph.node_mut(legacy_insert).unwrap().params.remove("wrap");

        let sub = graph.add(NodeKind::SubList, [0.; 2]).unwrap();
        let legacy_sub = graph.add(NodeKind::SubList, [0.; 2]).unwrap();
        for (node, start, count) in [(sub, -1., 5.), (legacy_sub, 1., 5.)] {
            graph.connect(source, node, "list").unwrap();
            let params = &mut graph.node_mut(node).unwrap().params;
            params.insert("start".into(), start);
            params.insert("count".into(), count);
        }
        graph
            .node_mut(sub)
            .unwrap()
            .params
            .insert("wrap".into(), 1.);
        graph.node_mut(legacy_sub).unwrap().params.remove("wrap");

        let bytes = serde_json::to_vec(&Project::new("sets wrap ports", graph)).unwrap();
        let graph = decode_project(&bytes).unwrap().graph;
        let result = Evaluator::default().evaluate(&graph, &|| false);
        for (node, expected) in [
            (insert, &[10., 20., 30., 99.][..]),
            (legacy_insert, &[10., 99., 20., 30.][..]),
            (sub, &[30., 10., 20., 30., 10.][..]),
            (legacy_sub, &[20., 30.][..]),
        ] {
            let output = result.outputs[&node].as_ref().unwrap();
            assert_eq!(output.branches[&vec![2, 3]], nums(expected));
            assert!(output.branches[&vec![8]].is_empty());
        }
    }

    /// Kernel-only measurement. The graph's MAX_ITEMS budget is intentionally unchanged.
    #[test]
    #[ignore = "opt-in million-item performance regression"]
    fn million_item_kernels() {
        let n = 1_000_000usize;
        let stop = || false;
        let list: Vec<_> = (0..n).map(|i| Value::Number(i as f64)).collect();
        let indices: Vec<_> = (0..n)
            .step_by(2)
            .rev()
            .map(|i| Value::Number(i as f64))
            .collect();
        let now = Instant::now();
        let removed: BTreeSet<_> = (0..n).step_by(2).rev().collect();
        let old: Vec<_> = list
            .iter()
            .enumerate()
            .filter(|(i, _)| !removed.contains(i))
            .map(|(_, v)| v.clone())
            .collect();
        let baseline = now.elapsed();
        let now = Instant::now();
        let new = cull_indices(&list, &indices, false, &stop).unwrap();
        eprintln!(
            "cull index: BTreeSet {baseline:?}, mask {:?}",
            now.elapsed()
        );
        assert_eq!(old, new);
        drop((old, new, removed));

        let payload = nums(&[99.]);
        let now = Instant::now();
        let mut buckets = BTreeMap::<usize, Vec<&Value>>::new();
        for i in (0..n).step_by(2).rev() {
            buckets.entry(i).or_default().push(&payload[0]);
        }
        let mut old = Vec::with_capacity(n + indices.len());
        for i in 0..=n {
            if let Some(items) = buckets.get(&i) {
                old.extend(items.iter().map(|&v| v.clone()));
            }
            if let Some(value) = list.get(i) {
                old.push(value.clone());
            }
        }
        let baseline = now.elapsed();
        let now = Instant::now();
        let new = insert_items(&list, &indices, &payload, false, &stop).unwrap();
        eprintln!(
            "insert: BTreeMap {baseline:?}, flat edits {:?}",
            now.elapsed()
        );
        assert_eq!(old, new);
        drop((old, new, buckets));

        let now = Instant::now();
        assert_eq!(
            crate::gh_nodes::run_list(crate::model::NodeKind::ListLength, &[&list], &stop).unwrap(),
            nums(&[n as f64])
        );
        let split_at = nums(&[(n / 2) as f64]);
        for (kind, expected) in [
            (crate::model::NodeKind::SetSplitHead, &list[..n / 2]),
            (crate::model::NodeKind::SetSplitTail, &list[n / 2..]),
        ] {
            let result = crate::gh_gaps2::run_list(kind, &[&list, &split_at], &stop).unwrap();
            assert_eq!(result, expected);
        }
        let selected = select_items(&list, &indices, false, &stop).unwrap();
        assert_eq!(selected, indices);
        let masked = cull_pattern(&list, &nums(&[1., 0.]), &stop).unwrap();
        assert_eq!(masked.len(), n / 2);
        assert_eq!(masked[n / 2 - 1], Value::Number((n - 2) as f64));
        drop((selected, masked));
        let reversed = copy_items(list.iter().rev(), n, &stop).unwrap();
        assert_eq!(reversed[0], list[n - 1]);
        let shifted = shift(&list, -1, true, &stop).unwrap();
        assert_eq!(shifted[0], list[n - 1]);
        let subset = sub_list(&list, -1, n, true, &stop).unwrap();
        assert_eq!(shifted, subset);
        drop((shifted, subset));
        let sorted = sort_numbers(&reversed, &stop).unwrap();
        assert_eq!(sorted, list);
        drop(sorted);
        let sorted = sort_by_keys(&list, &reversed, &stop).unwrap();
        assert_eq!(sorted, reversed);
        drop((sorted, reversed));
        let replaced = replace_items(&list, &indices, &payload, false, &stop).unwrap();
        assert_eq!(replaced[n - 2], payload[0]);
        assert_eq!(replaced[n - 1], list[n - 1]);
        eprintln!("other list kernels combined: {:?}", now.elapsed());
    }
}
