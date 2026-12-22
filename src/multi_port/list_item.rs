//! List Item's GH1 signed-offset output contract.
//!
//! This is a node-local kernel over already matched input branches. The staged
//! native PortGraph owns declarations and wires; the evaluator owns scheduling,
//! input matching, defaults, transforms, cancellation and publication.
use super::graph::PortGraph;
use super::{OutputPort, PRIMARY_PORT, PortId, PortRef};
use crate::data_tree::{BranchMatch, validate_path};
use crate::engine::cancelled;
use crate::model::{DataType, MAX_ITEMS, MAX_TOTAL_WEIGHT, NodeId, NodeKind, Tree, Value};
use std::collections::{BTreeMap, BTreeSet};

/// NODES safety/representation limit, not a Grasshopper limit. The staged
/// OutputPort contract requires static labels.
pub const MAX_OFFSET: usize = 32;

/// IDs are independent of visual position; zero retains the legacy primary.
pub fn port_id(offset: i32) -> Option<PortId> {
    if offset.unsigned_abs() as usize > MAX_OFFSET {
        return None;
    }
    Some(if offset == 0 {
        PRIMARY_PORT
    } else if offset > 0 {
        offset.unsigned_abs() * 2 - 1
    } else {
        offset.unsigned_abs() * 2
    })
}

pub(super) fn offset_for(id: PortId) -> Option<i32> {
    if id == PRIMARY_PORT {
        return Some(0);
    }
    if id > (MAX_OFFSET as u32) * 2 {
        return None;
    }
    let magnitude = id.div_ceil(2) as i32;
    Some(if id & 1 == 0 { -magnitude } else { magnitude })
}

fn descriptor(offset: i32) -> Option<OutputPort> {
    let label = match offset {
        -32 => "-32",
        -31 => "-31",
        -30 => "-30",
        -29 => "-29",
        -28 => "-28",
        -27 => "-27",
        -26 => "-26",
        -25 => "-25",
        -24 => "-24",
        -23 => "-23",
        -22 => "-22",
        -21 => "-21",
        -20 => "-20",
        -19 => "-19",
        -18 => "-18",
        -17 => "-17",
        -16 => "-16",
        -15 => "-15",
        -14 => "-14",
        -13 => "-13",
        -12 => "-12",
        -11 => "-11",
        -10 => "-10",
        -9 => "-9",
        -8 => "-8",
        -7 => "-7",
        -6 => "-6",
        -5 => "-5",
        -4 => "-4",
        -3 => "-3",
        -2 => "-2",
        -1 => "-1",
        0 => "i",
        1 => "+1",
        2 => "+2",
        3 => "+3",
        4 => "+4",
        5 => "+5",
        6 => "+6",
        7 => "+7",
        8 => "+8",
        9 => "+9",
        10 => "+10",
        11 => "+11",
        12 => "+12",
        13 => "+13",
        14 => "+14",
        15 => "+15",
        16 => "+16",
        17 => "+17",
        18 => "+18",
        19 => "+19",
        20 => "+20",
        21 => "+21",
        22 => "+22",
        23 => "+23",
        24 => "+24",
        25 => "+25",
        26 => "+26",
        27 => "+27",
        28 => "+28",
        29 => "+29",
        30 => "+30",
        31 => "+31",
        32 => "+32",
        _ => return None,
    };
    Some(OutputPort {
        id: port_id(offset)?,
        label,
        kind: DataType::Any,
    })
}

pub(super) fn extra_layout(before: usize, after: usize) -> Result<Vec<OutputPort>, String> {
    if before > MAX_OFFSET || after > MAX_OFFSET {
        return Err("List Item の追加出力数が上限を超えました。".into());
    }
    Ok((-(before as i32)..=after as i32)
        .filter(|&offset| offset != 0)
        .filter_map(descriptor)
        .collect())
}

fn check_node(graph: &PortGraph, node: NodeId) -> Result<(), String> {
    let authored = graph
        .metadata()
        .node(node)
        .ok_or("List Item がありません。")?;
    if authored.kind != NodeKind::ListItem || authored.baked.is_some() {
        return Err("編集可能な List Item ノードを指定してください。".into());
    }
    Ok(())
}

/// Compare-and-replace through the existing native graph API. Existing ports
/// keep their IDs and wires when growth inserts negative or positive outputs.
/// The current model intentionally rejects removal (even if unwired); that
/// error must be surfaced, not bypassed with a reconstructed graph.
pub fn resize(
    graph: &mut PortGraph,
    node: NodeId,
    expected: (usize, usize),
    next: (usize, usize),
) -> Result<bool, String> {
    check_node(graph, node)?;
    let old = extra_layout(expected.0, expected.1)?;
    let new = extra_layout(next.0, next.1)?;
    graph
        .replace_extra_outputs(node, &old, &new)
        .map_err(|error| error.to_string())
}

/// Node-local visual order (negative offsets, i, positive offsets).
/// Generic graph outputs still place the immutable primary descriptor first.
pub fn layout(graph: &PortGraph, node: NodeId) -> Result<Vec<OutputPort>, String> {
    check_node(graph, node)?;
    let extra = graph
        .extra_outputs()
        .get(&node)
        .map_or(&[][..], Vec::as_slice);
    let mut before = 0;
    let mut after = 0;
    for port in extra {
        match offset_for(port.id) {
            Some(offset) if offset < 0 => before = before.max(offset.unsigned_abs() as usize),
            Some(offset) if offset > 0 => after = after.max(offset as usize),
            _ => return Err("List Item の追加出力 ID が無効です。".into()),
        }
    }
    if extra != extra_layout(before, after)?.as_slice() {
        return Err("List Item の追加出力宣言が不正です。".into());
    }
    Ok((-(before as i32)..=after as i32)
        .filter_map(descriptor)
        .collect())
}

/// Keep existing numeric rounding for ordinary indices, but reject values that
/// cannot be represented as a signed integer instead of saturating a cast.
fn integer(value: &Value) -> Result<i64, String> {
    let raw = value.number()?.round();
    if raw < i64::MIN as f64 || raw >= -(i64::MIN as f64) {
        return Err("List Item の番号が整数の範囲外です。".into());
    }
    Ok(raw as i64)
}

struct OutputState {
    endpoint: PortRef,
    offset: i32,
    result: Result<Tree, String>,
    items: usize,
    weight: usize,
}

fn charge(
    state: &mut OutputState,
    total: &mut usize,
    weight: usize,
    item: bool,
) -> Result<(), String> {
    state.weight = state.weight.saturating_add(weight);
    *total = total.saturating_add(weight);
    if item {
        state.items = state.items.saturating_add(1);
    }
    if state.items > MAX_ITEMS || state.weight > MAX_TOTAL_WEIGHT / 2 || *total > MAX_TOTAL_WEIGHT {
        return Err("List Item の出力容量が上限を超えました。".into());
    }
    Ok(())
}

/// Evaluate all configured ports from one traversal of already matched L/i/W
/// branches. A non-wrapped out-of-range index fails only its own output: NODES
/// has no native Null item, so it must not silently substitute zero or drop an
/// index. Cancellation and malformed input/budget errors fail the whole call.
pub fn solve_matched<'a>(
    graph: &PortGraph,
    node: NodeId,
    branches: impl IntoIterator<Item = BranchMatch<'a>>,
    cancel: &dyn Fn() -> bool,
) -> Result<BTreeMap<PortRef, Result<Tree, String>>, String> {
    solve_matched_impl(graph, node, None, branches, cancel)
}

/// Evaluate only explicitly requested, declared endpoints. Unrequested
/// lanes do not allocate output trees or charge the aggregate output budget.
/// Input, path, cancellation, and requested-port validation stay strict.
pub fn solve_requested_matched<'a>(
    graph: &PortGraph,
    node: NodeId,
    requested: &BTreeSet<PortId>,
    branches: impl IntoIterator<Item = BranchMatch<'a>>,
    cancel: &dyn Fn() -> bool,
) -> Result<BTreeMap<PortRef, Result<Tree, String>>, String> {
    solve_matched_impl(graph, node, Some(requested), branches, cancel)
}

fn solve_matched_impl<'a>(
    graph: &PortGraph,
    node: NodeId,
    requested: Option<&BTreeSet<PortId>>,
    branches: impl IntoIterator<Item = BranchMatch<'a>>,
    cancel: &dyn Fn() -> bool,
) -> Result<BTreeMap<PortRef, Result<Tree, String>>, String> {
    cancelled(cancel)?;
    let declared = layout(graph, node)?;
    if let Some(requested) = requested
        && (requested.is_empty()
            || requested
                .iter()
                .any(|id| !declared.iter().any(|p| p.id == *id)))
    {
        return Err("List Item の要求出力 ID が無効です。".into());
    }
    let mut states = Vec::new();
    for port in declared {
        if requested.is_some_and(|ids| !ids.contains(&port.id)) {
            continue;
        }
        states.push(OutputState {
            endpoint: PortRef {
                node,
                port: port.id,
            },
            offset: offset_for(port.id).ok_or("List Item の出力 ID が無効です。")?,
            result: Ok(Tree::default()),
            items: 0,
            weight: 0,
        });
    }
    let mut seen = BTreeSet::new();
    let mut total = 0usize;
    for branch in branches {
        cancelled(cancel)?;
        validate_path(&branch.path)?;
        if seen.len() >= MAX_ITEMS || !seen.insert(branch.path.clone()) {
            return Err("List Item の枝が重複しているか多すぎます。".into());
        }
        let [list, indices, wraps] = branch.lists.as_slice() else {
            return Err("List Item には L/i/W の3入力が必要です。".into());
        };
        if branch.lists.iter().any(|values| values.len() > MAX_ITEMS) {
            return Err("List Item の入力リストが長すぎます。".into());
        }
        let mut selected = Vec::new();
        let mut wrap = false;
        if let Some(setting) = wraps
            .first()
            .filter(|_| !list.is_empty() && !indices.is_empty())
        {
            wrap = setting.number()? != 0.;
            for value in *indices {
                cancelled(cancel)?;
                selected.push(integer(value)?);
            }
        }
        for state in &mut states {
            cancelled(cancel)?;
            if state.result.is_err() {
                continue;
            }
            charge(state, &mut total, branch.path.len() + 1, false)?;
            let mut values = Vec::new();
            for &raw in &selected {
                cancelled(cancel)?;
                // Widen before applying the offset; even i64::MIN/MAX-adjacent
                // indices can be wrapped without overflow.
                let effective = i128::from(raw) + i128::from(state.offset);
                let index = if wrap {
                    effective.rem_euclid(list.len() as i128)
                } else {
                    effective
                };
                let Some(value) = usize::try_from(index)
                    .ok()
                    .and_then(|index| list.get(index))
                else {
                    state.result = Err(format!(
                        "List Item: 番号 {effective} は範囲外です (Null 未対応)。"
                    ));
                    break;
                };
                charge(state, &mut total, value.weight(), true)?;
                values.push(value.clone());
            }
            if let Ok(tree) = &mut state.result {
                tree.branches.insert(branch.path.clone(), values);
            }
        }
    }
    let mut results = BTreeMap::new();
    for state in states {
        cancelled(cancel)?;
        if let Ok(tree) = &state.result {
            graph
                .validate_output_tree(state.endpoint, tree)
                .map_err(|error| error.to_string())?;
        }
        results.insert(state.endpoint, state.result);
    }
    cancelled(cancel)?;
    Ok(results)
}
