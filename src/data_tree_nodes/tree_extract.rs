//! Local Tree Branch / Tree Item selection semantics.
//! This deliberately does not change the shared Data Tree representation or evaluator.
use crate::data_tree as dt;
use crate::engine::cancelled;
use crate::model::{MAX_ITEMS, MAX_TOTAL_WEIGHT, Node, NodeKind, Tree, Value};

fn requested_paths(
    tree: &Tree,
    ignore_empty: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<dt::Path>, String> {
    let mut paths = Vec::with_capacity(tree.branches.len());
    for components in tree.branches.values() {
        cancelled(cancel)?;
        if components.is_empty() {
            // A zero-item selector branch does not encode a Path. Keep the
            // previous Tree Branch behavior for empty neighbors only.
            if ignore_empty {
                continue;
            }
            return Err("パスの指定が空です。".into());
        }
        if components.len() > dt::MAX_DEPTH {
            return Err("パスが深すぎます。".into());
        }
        let mut path = Vec::with_capacity(components.len());
        for component in components {
            cancelled(cancel)?;
            let number = component.number()?;
            if number.fract() != 0. || number < 0. || number > i32::MAX as f64 {
                return Err("パスの各番号は非負の整数にしてください。".into());
            }
            path.push(number as u32);
        }
        dt::validate_path(&path)?;
        paths.push(path);
    }
    if paths.is_empty() {
        return Err("パスを指定してください。".into());
    }
    Ok(paths)
}

fn append_values(
    output: &mut Tree,
    path: &[u32],
    values: &[Value],
    item_count: &mut usize,
    weight: &mut usize,
    cancel: &dyn Fn() -> bool,
) -> Result<(), String> {
    let new_path = !output.branches.contains_key(path);
    let next_count = item_count
        .checked_add(values.len())
        .ok_or("抽出結果の要素数がオーバーフローしました。")?;
    if next_count > MAX_ITEMS || (new_path && output.branches.len() >= MAX_ITEMS) {
        return Err("抽出結果の件数が上限を超えました。".into());
    }

    let mut next_weight = *weight;
    if new_path {
        next_weight = next_weight.saturating_add(path.len() + 1);
    }
    for value in values {
        cancelled(cancel)?;
        next_weight = next_weight.saturating_add(value.weight());
    }
    if next_weight > MAX_TOTAL_WEIGHT / 2 {
        return Err("抽出結果の容量が上限を超えました。".into());
    }

    let branch = output.branches.entry(path.to_vec()).or_default();
    for value in values {
        cancelled(cancel)?;
        branch.push(value.clone());
    }
    *item_count = next_count;
    *weight = next_weight;
    Ok(())
}

pub(super) fn run<T: std::borrow::Borrow<Tree>>(
    node: &Node,
    inputs: &[T],
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    cancelled(cancel)?;
    let specs = node.kind.spec().inputs;
    // Older direct callers supplied Tree, Path and Index before the Wrap port
    // was added. Preserve that adapter shape with Wrap=false.
    let legacy_item = node.kind == NodeKind::TreeItem && inputs.len() + 1 == specs.len();
    if inputs.len() != specs.len() && !legacy_item {
        return Err("入力数が一致しません。".into());
    }
    for (spec, input) in specs.iter().take(inputs.len()).zip(inputs) {
        let input = input.borrow();
        dt::validate_topology(input)?;
        for values in input.branches.values() {
            super::validate_port(spec, values)?;
        }
    }

    let tree = inputs.first().ok_or("ツリーがありません。")?.borrow();
    let path_input = inputs.get(1).ok_or("パスを指定してください。")?.borrow();
    let paths = requested_paths(path_input, node.kind == NodeKind::TreeBranch, cancel)?;
    let mut output = Tree::default();
    let mut item_count = 0usize;
    let mut weight = 0usize;

    match node.kind {
        NodeKind::TreeBranch => {
            for path in &paths {
                cancelled(cancel)?;
                let Some(branch) = dt::branch(tree, path) else {
                    let missing = dt::path_text(path);
                    return Err(format!("指定した枝 {missing} がありません。"));
                };
                // Tree keys are unique. Repeated path requests therefore append
                // the same branch again to that path, in selector order.
                append_values(
                    &mut output,
                    path,
                    branch,
                    &mut item_count,
                    &mut weight,
                    cancel,
                )?;
            }
        }
        NodeKind::TreeItem => {
            let index_input = inputs.get(2).ok_or("番号を指定してください。")?.borrow();
            let mut indices = Vec::new();
            for branch in index_input.branches.values() {
                for value in branch {
                    cancelled(cancel)?;
                    indices.push(value.number()?);
                }
            }
            if indices.is_empty() {
                return Err("番号を指定してください。".into());
            }
            let wrap = if legacy_item {
                false
            } else {
                super::first(inputs, 3)? == 1.
            };

            // GH's ordinary Longest matching repeats the last item of the
            // shorter list. Apply it only to these node-local selectors.
            let selections = paths.len().max(indices.len());
            for ordinal in 0..selections {
                cancelled(cancel)?;
                let path = &paths[ordinal.min(paths.len() - 1)];
                let index = indices[ordinal.min(indices.len() - 1)];
                let branch = dt::branch(tree, path).ok_or("指定した枝がありません。")?;
                let selected = super::index_of(index, branch.len(), wrap)?;
                let value = branch.get(selected).ok_or("指定した要素がありません。")?;
                append_values(
                    &mut output,
                    path,
                    std::slice::from_ref(value),
                    &mut item_count,
                    &mut weight,
                    cancel,
                )?;
            }
        }
        _ => return Err("Tree Branch / Tree Item 以外のノードです。".into()),
    }

    cancelled(cancel)?;
    dt::validate_topology(&output)?;
    Ok(output)
}
